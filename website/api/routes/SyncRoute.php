<?php

declare(strict_types=1);

namespace routes;

use app\Auth\AuthException;
use app\Billing\Entitlements;
use app\Http\BearerAuth;
use app\Http\Body;
use app\Http\Json;
use app\Storage\BlobStores;
use app\Sync\Cleanup;
use app\Sync\GameVersion;
use app\Sync\Instances;
use app\Sync\Lapses;
use app\Sync\Manifest;
use app\Sync\Quota;
use app\Sync\Uploads;
use app\Sync\Versions;
use Psr\Http\Message\ResponseInterface;
use Psr\Http\Message\ServerRequestInterface;
use Slim\App;

/**
 * Storage, instances, uploads and version history, under /api/storage and /api/instances. Every route needs a bearer
 * access token. Failures are thrown as AuthException, which the error handler turns into {"error": code}.
 */
final class SyncRoute
{
    public static function configure(App $app): void
    {
        $app->get('/storage', [self::class, 'storage'])->add(new BearerAuth());

        $app->post('/instances', [self::class, 'createInstance'])->add(new BearerAuth());
        $app->get('/instances', [self::class, 'listInstances'])->add(new BearerAuth());
        $app->get('/instances/{id}', [self::class, 'showInstance'])->add(new BearerAuth());
        $app->delete('/instances/{id}', [self::class, 'deleteInstance'])->add(new BearerAuth());

        $app->post('/instances/{id}/uploads', [self::class, 'beginUpload'])->add(new BearerAuth());
        $app->post('/instances/{id}/uploads/{uploadId}/commit', [self::class, 'commitUpload'])->add(new BearerAuth());
        $app->post('/instances/{id}/uploads/{uploadId}/urls', [self::class, 'uploadUrls'])->add(new BearerAuth());

        $app->get('/instances/{id}/versions', [self::class, 'listVersions'])->add(new BearerAuth());
        // Registered before /versions/{versionId}, so "latest" is not read as a version id.
        $app->get('/instances/{id}/versions/latest', [self::class, 'latestVersion'])->add(new BearerAuth());
        $app->get('/instances/{id}/versions/{versionId}', [self::class, 'showVersion'])->add(new BearerAuth());
        $app->delete('/instances/{id}/versions/{versionId}', [self::class, 'deleteVersion'])->add(new BearerAuth());
    }

    /** GET /api/storage */
    public static function storage(ServerRequestInterface $request, ResponseInterface $response): ResponseInterface
    {
        $userId = SyncGuard::account($request);
        $entitlements = Entitlements::for($userId);

        return Json::respond($response, [
            'used_bytes' => Quota::usedBytes($userId),
            'limit_bytes' => $entitlements['storage_bytes'],
            'plan' => $entitlements['plan'],
            'name' => $entitlements['name'],
        ]);
    }

    /** POST /api/instances */
    public static function createInstance(ServerRequestInterface $request, ResponseInterface $response): ResponseInterface
    {
        $userId = SyncGuard::account($request, verified: true);
        SyncGuard::assertPlan($userId);

        $body = Body::parse($request, optional: true);
        $name = $body['name'] ?? null;
        if (!Instances::validName($name)) {
            throw new AuthException('invalid_name', 400);
        }

        return Json::respond($response, ['instance' => Instances::create($userId, $name)], 201);
    }

    /** GET /api/instances */
    public static function listInstances(ServerRequestInterface $request, ResponseInterface $response): ResponseInterface
    {
        $userId = SyncGuard::account($request);

        return Json::respond($response, ['instances' => Instances::listFor($userId)]);
    }

    /** GET /api/instances/{id} */
    public static function showInstance(ServerRequestInterface $request, ResponseInterface $response, array $args): ResponseInterface
    {
        $userId = SyncGuard::account($request);
        $instanceId = SyncGuard::id($args);
        $role = SyncGuard::role($userId, $instanceId);

        $instance = Instances::find($instanceId, $role);
        if ($instance === null) {
            throw new AuthException('not_found', 404);
        }

        return Json::respond($response, ['instance' => $instance]);
    }

    /** DELETE /api/instances/{id} */
    public static function deleteInstance(ServerRequestInterface $request, ResponseInterface $response, array $args): ResponseInterface
    {
        $userId = SyncGuard::account($request);
        $instanceId = SyncGuard::id($args);

        SyncGuard::owner($userId, $instanceId);

        Instances::delete($instanceId);

        return $response->withStatus(204);
    }

    /** POST /api/instances/{id}/uploads */
    public static function beginUpload(ServerRequestInterface $request, ResponseInterface $response, array $args): ResponseInterface
    {
        $userId = SyncGuard::account($request, verified: true);
        $instanceId = SyncGuard::id($args);
        // Only the owner writes the main line. Editors propose through change requests.
        SyncGuard::owner($userId, $instanceId);
        SyncGuard::assertPlan($userId);
        Lapses::assertWritable($instanceId);

        $store = BlobStores::current();

        SyncGuard::limitUploadStarts($userId);

        // A body that is not JSON, or is too large to be a manifest, is refused as an invalid manifest.
        try {
            $body = Body::parse($request, maxBytes: Manifest::MAX_BODY_BYTES);
        } catch (AuthException) {
            throw new AuthException('invalid_manifest', 400);
        }

        $files = Manifest::validate($body['files'] ?? null);
        $deviceId = SyncGuard::deviceId($body);
        $details = GameVersion::fromBody($body);
        $details['message'] = GameVersion::message($body['message'] ?? null);
        $details['base_version_id'] = Uploads::assertBase($instanceId, $body);

        $started = Uploads::begin($userId, $instanceId, $files, $deviceId, $store, Uploads::PURPOSE_VERSION, $details);

        return Json::respond($response, $started, 201);
    }

    /** POST /api/instances/{id}/uploads/{uploadId}/commit */
    public static function commitUpload(ServerRequestInterface $request, ResponseInterface $response, array $args): ResponseInterface
    {
        $userId = SyncGuard::account($request, verified: true);
        $instanceId = SyncGuard::id($args);
        SyncGuard::writer($userId, $instanceId);
        SyncGuard::assertPlan($userId);

        $uploadId = (string) ($args['uploadId'] ?? '');
        if (preg_match('/^[0-9a-f]{32}$/D', $uploadId) !== 1) {
            throw new AuthException('not_found', 404);
        }

        $result = Uploads::commit($userId, $instanceId, $uploadId, BlobStores::current());

        if (isset($result['missing'])) {
            return Json::respond($response, ['error' => 'upload_incomplete', 'missing' => $result['missing']], 409);
        }

        // A new request is created (201); a request's new proposal replaces the old one (200).
        return match ($result['purpose']) {
            Uploads::PURPOSE_REQUEST => Json::respond($response, ['change_request' => $result['change_request']], 201),
            Uploads::PURPOSE_REQUEST_UPDATE => Json::respond($response, ['change_request' => $result['change_request']]),
            default => Json::respond($response, ['version' => $result['version']], 201),
        };
    }

    /**
     * POST /api/instances/{id}/uploads/{uploadId}/urls: fresh PUT URLs for the blobs an open session still needs. The
     * session must be the caller's, as for a commit; it counts against its own limit, not the upload starts.
     */
    public static function uploadUrls(ServerRequestInterface $request, ResponseInterface $response, array $args): ResponseInterface
    {
        $userId = SyncGuard::account($request, verified: true);
        $instanceId = SyncGuard::id($args);
        SyncGuard::writer($userId, $instanceId);
        SyncGuard::assertPlan($userId);

        $uploadId = (string) ($args['uploadId'] ?? '');
        if (preg_match('/^[0-9a-f]{32}$/D', $uploadId) !== 1) {
            throw new AuthException('not_found', 404);
        }

        $store = BlobStores::current();
        SyncGuard::limitUrlRefreshes($userId);

        return Json::respond($response, Uploads::freshUrls($userId, $instanceId, $uploadId, $store));
    }

    /** GET /api/instances/{id}/versions */
    public static function listVersions(ServerRequestInterface $request, ResponseInterface $response, array $args): ResponseInterface
    {
        $userId = SyncGuard::account($request);
        $instanceId = SyncGuard::id($args);
        SyncGuard::role($userId, $instanceId);

        return Json::respond($response, ['versions' => Versions::list($instanceId)]);
    }

    /** GET /api/instances/{id}/versions/latest */
    public static function latestVersion(ServerRequestInterface $request, ResponseInterface $response, array $args): ResponseInterface
    {
        $userId = SyncGuard::account($request);
        $instanceId = SyncGuard::id($args);
        SyncGuard::role($userId, $instanceId);

        $latest = Versions::latest($instanceId, BlobStores::current());
        if ($latest === null) {
            throw new AuthException('not_found', 404);
        }

        return Json::respond($response, $latest);
    }

    /** GET /api/instances/{id}/versions/{versionId} */
    public static function showVersion(ServerRequestInterface $request, ResponseInterface $response, array $args): ResponseInterface
    {
        $userId = SyncGuard::account($request);
        $instanceId = SyncGuard::id($args);
        SyncGuard::role($userId, $instanceId);

        $versionId = (string) ($args['versionId'] ?? '');
        if (preg_match('/^[1-9][0-9]{0,18}$/D', $versionId) !== 1) {
            throw new AuthException('not_found', 404);
        }

        $version = Versions::one($instanceId, (int) $versionId, BlobStores::current());
        if ($version === null) {
            throw new AuthException('not_found', 404);
        }

        return Json::respond($response, $version);
    }

    /** DELETE /api/instances/{id}/versions/{versionId}: removes an old version. The owner only, and never the head. */
    public static function deleteVersion(ServerRequestInterface $request, ResponseInterface $response, array $args): ResponseInterface
    {
        $userId = SyncGuard::account($request);
        $instanceId = SyncGuard::id($args);
        SyncGuard::owner($userId, $instanceId);
        $versionId = SyncGuard::id($args, 'versionId');

        Cleanup::deleteVersion($instanceId, $versionId);

        return $response->withStatus(204);
    }
}
