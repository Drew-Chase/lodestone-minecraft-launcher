<?php

declare(strict_types=1);

namespace routes;

use app\Auth\AuthException;
use app\Http\BearerAuth;
use app\Http\Body;
use app\Http\Json;
use app\Storage\BlobStores;
use app\Sync\Access;
use app\Sync\ChangeRequests;
use app\Sync\Lapses;
use app\Sync\Manifest;
use app\Sync\RequestDetail;
use app\Sync\RequestMerge;
use app\Sync\RequestReviews;
use app\Sync\ThreeWay;
use app\Sync\Uploads;
use Psr\Http\Message\ResponseInterface;
use Psr\Http\Message\ServerRequestInterface;
use Slim\App;

/**
 * Change requests under /api/instances/{id}/change-requests. An owner or editor opens one by uploading a proposal, which
 * the upload commit route (SyncRoute) turns into the request. Every role on the instance reads and comments; the author or
 * the owner closes and reopens; only the owner merges.
 */
final class ChangeRequestRoute
{
    private const STATUSES = [ChangeRequests::OPEN, ChangeRequests::CLOSED, ChangeRequests::MERGED];

    public static function configure(App $app): void
    {
        $base = '/instances/{id}/change-requests';

        $app->post($base, [self::class, 'create'])->add(new BearerAuth());
        $app->get($base, [self::class, 'list'])->add(new BearerAuth());
        $app->get("$base/{requestId}", [self::class, 'show'])->add(new BearerAuth());
        $app->post("$base/{requestId}/uploads", [self::class, 'update'])->add(new BearerAuth());
        $app->post("$base/{requestId}/comments", [self::class, 'comment'])->add(new BearerAuth());
        $app->patch("$base/{requestId}/comments/{commentId}", [self::class, 'editComment'])->add(new BearerAuth());
        $app->delete("$base/{requestId}/comments/{commentId}", [self::class, 'deleteComment'])->add(new BearerAuth());
        $app->post("$base/{requestId}/reviews", [self::class, 'review'])->add(new BearerAuth());
        $app->delete("$base/{requestId}/reviews", [self::class, 'withdrawReview'])->add(new BearerAuth());
        $app->post("$base/{requestId}/close", [self::class, 'close'])->add(new BearerAuth());
        $app->post("$base/{requestId}/reopen", [self::class, 'reopen'])->add(new BearerAuth());
        $app->post("$base/{requestId}/merge", [self::class, 'merge'])->add(new BearerAuth());
    }

    /** POST /api/instances/{id}/change-requests: begins the upload of a new request's proposal. */
    public static function create(ServerRequestInterface $request, ResponseInterface $response, array $args): ResponseInterface
    {
        [$userId, $instanceId, $body] = self::beginChecks($request, $args);

        $files = Manifest::validate($body['files'] ?? null);
        $deviceId = SyncGuard::deviceId($body);
        $details = ChangeRequests::details($instanceId, $body, creating: true);

        $started = Uploads::begin(
            $userId,
            $instanceId,
            $files,
            $deviceId,
            BlobStores::current(),
            Uploads::PURPOSE_REQUEST,
            $details,
        );

        return Json::respond($response, $started, 201);
    }

    /** POST /api/instances/{id}/change-requests/{requestId}/uploads: begins the upload of a request's new proposal. */
    public static function update(ServerRequestInterface $request, ResponseInterface $response, array $args): ResponseInterface
    {
        $requestId = SyncGuard::id($args, 'requestId');
        [$userId, $instanceId, $body] = self::beginChecks($request, $args);
        ChangeRequests::assertUpdatable($instanceId, $requestId, $userId);

        $files = Manifest::validate($body['files'] ?? null);
        $deviceId = SyncGuard::deviceId($body);
        $details = ChangeRequests::details($instanceId, $body, creating: false);
        $details['change_request_id'] = $requestId;

        $started = Uploads::begin(
            $userId,
            $instanceId,
            $files,
            $deviceId,
            BlobStores::current(),
            Uploads::PURPOSE_REQUEST_UPDATE,
            $details,
        );

        return Json::respond($response, $started, 201);
    }

    /** GET /api/instances/{id}/change-requests?status=open|closed|merged|all (open by default) */
    public static function list(ServerRequestInterface $request, ResponseInterface $response, array $args): ResponseInterface
    {
        $userId = SyncGuard::account($request);
        $instanceId = SyncGuard::id($args);
        SyncGuard::role($userId, $instanceId);

        $status = $request->getQueryParams()['status'] ?? ChangeRequests::OPEN;
        if ($status !== 'all' && !in_array($status, self::STATUSES, true)) {
            throw new AuthException('invalid_status', 400);
        }

        return Json::respond($response, [
            'change_requests' => ChangeRequests::list($instanceId, $status === 'all' ? null : $status),
        ]);
    }

    /** GET /api/instances/{id}/change-requests/{requestId} */
    public static function show(ServerRequestInterface $request, ResponseInterface $response, array $args): ResponseInterface
    {
        $userId = SyncGuard::account($request);
        $instanceId = SyncGuard::id($args);
        SyncGuard::role($userId, $instanceId);
        $requestId = SyncGuard::id($args, 'requestId');

        return Json::respond($response, RequestDetail::show($instanceId, $requestId, BlobStores::current()));
    }

    /** POST /api/instances/{id}/change-requests/{requestId}/comments */
    public static function comment(ServerRequestInterface $request, ResponseInterface $response, array $args): ResponseInterface
    {
        $userId = SyncGuard::account($request, verified: true);
        $instanceId = SyncGuard::id($args);
        SyncGuard::role($userId, $instanceId);
        $requestId = SyncGuard::id($args, 'requestId');

        $body = Body::parse($request, optional: true);
        $comment = RequestDetail::comment($instanceId, $requestId, $userId, $body['body'] ?? null);

        return Json::respond($response, ['comment' => $comment], 201);
    }

    /** PATCH /api/instances/{id}/change-requests/{requestId}/comments/{commentId} */
    public static function editComment(ServerRequestInterface $request, ResponseInterface $response, array $args): ResponseInterface
    {
        $userId = SyncGuard::account($request, verified: true);
        $instanceId = SyncGuard::id($args);
        SyncGuard::role($userId, $instanceId);
        $requestId = SyncGuard::id($args, 'requestId');
        $commentId = SyncGuard::id($args, 'commentId');

        $body = Body::parse($request, optional: true);
        $comment = RequestDetail::editComment($instanceId, $requestId, $commentId, $userId, $body['body'] ?? null);

        return Json::respond($response, ['comment' => $comment]);
    }

    /** DELETE /api/instances/{id}/change-requests/{requestId}/comments/{commentId} */
    public static function deleteComment(ServerRequestInterface $request, ResponseInterface $response, array $args): ResponseInterface
    {
        $userId = SyncGuard::account($request, verified: true);
        $instanceId = SyncGuard::id($args);
        $role = SyncGuard::role($userId, $instanceId);
        $requestId = SyncGuard::id($args, 'requestId');
        $commentId = SyncGuard::id($args, 'commentId');

        RequestDetail::deleteComment($instanceId, $requestId, $commentId, $userId, $role === Access::OWNER);

        return $response->withStatus(204);
    }

    /** POST /api/instances/{id}/change-requests/{requestId}/reviews: approves or asks for changes, as an owner or editor. */
    public static function review(ServerRequestInterface $request, ResponseInterface $response, array $args): ResponseInterface
    {
        $userId = SyncGuard::account($request, verified: true);
        $instanceId = SyncGuard::id($args);
        SyncGuard::writer($userId, $instanceId);
        $requestId = SyncGuard::id($args, 'requestId');

        $body = Body::parse($request, optional: true);
        $review = RequestReviews::review($instanceId, $requestId, $userId, $body['state'] ?? null, $body['body'] ?? null);

        return Json::respond($response, ['review' => $review]);
    }

    /** DELETE /api/instances/{id}/change-requests/{requestId}/reviews: withdraws the caller's review. */
    public static function withdrawReview(ServerRequestInterface $request, ResponseInterface $response, array $args): ResponseInterface
    {
        $userId = SyncGuard::account($request);
        $instanceId = SyncGuard::id($args);
        SyncGuard::role($userId, $instanceId);
        $requestId = SyncGuard::id($args, 'requestId');

        RequestReviews::withdraw($instanceId, $requestId, $userId);

        return $response->withStatus(204);
    }

    /** POST /api/instances/{id}/change-requests/{requestId}/close */
    public static function close(ServerRequestInterface $request, ResponseInterface $response, array $args): ResponseInterface
    {
        return self::setOpen($request, $response, $args, open: false);
    }

    /** POST /api/instances/{id}/change-requests/{requestId}/reopen */
    public static function reopen(ServerRequestInterface $request, ResponseInterface $response, array $args): ResponseInterface
    {
        return self::setOpen($request, $response, $args, open: true);
    }

    /** POST /api/instances/{id}/change-requests/{requestId}/merge */
    public static function merge(ServerRequestInterface $request, ResponseInterface $response, array $args): ResponseInterface
    {
        $userId = SyncGuard::account($request, verified: true);
        $instanceId = SyncGuard::id($args);
        SyncGuard::owner($userId, $instanceId);
        Lapses::assertWritable($instanceId);
        $requestId = SyncGuard::id($args, 'requestId');

        $body = Body::parse($request, optional: true);
        $resolve = ThreeWay::resolutions($body['resolve'] ?? null);

        $merged = RequestMerge::merge($instanceId, $requestId, $userId, $resolve);
        if (isset($merged['conflicts'])) {
            return Json::respond($response, [
                'error' => 'merge_conflict',
                'paths' => $merged['conflicts'],
                'game' => $merged['game'],
            ], 409);
        }

        return Json::respond($response, $merged, 201);
    }

    /**
     * Closes or reopens. Reopening needs a writer's role, since an open request can then be updated and merged; closing
     * needs only a role, so an author whose access was lowered can still withdraw a request.
     *
     * @param array<string, mixed> $args
     */
    private static function setOpen(
        ServerRequestInterface $request,
        ResponseInterface $response,
        array $args,
        bool $open,
    ): ResponseInterface {
        $userId = SyncGuard::account($request);
        $instanceId = SyncGuard::id($args);
        $role = $open ? SyncGuard::writer($userId, $instanceId) : SyncGuard::role($userId, $instanceId);
        $requestId = SyncGuard::id($args, 'requestId');

        $changed = ChangeRequests::setOpen($instanceId, $requestId, $userId, $role === Access::OWNER, $open);

        return Json::respond($response, ['change_request' => $changed]);
    }

    /**
     * The checks an upload of a proposal shares with a version upload: a verified account, a writer's role, the uploader's
     * plan, the upload start limit, and a body small enough to be a manifest.
     *
     * @param array<string, mixed> $args
     * @return array{0: int, 1: int, 2: array<string, mixed>}
     */
    private static function beginChecks(ServerRequestInterface $request, array $args): array
    {
        $userId = SyncGuard::account($request, verified: true);
        $instanceId = SyncGuard::id($args);
        SyncGuard::writer($userId, $instanceId);
        SyncGuard::assertPlan($userId);
        Lapses::assertWritable($instanceId);
        BlobStores::current();
        SyncGuard::limitUploadStarts($userId);

        // A body that is not JSON, or is too large to be a manifest, is refused as an invalid manifest.
        try {
            $body = Body::parse($request, maxBytes: Manifest::MAX_BODY_BYTES);
        } catch (AuthException) {
            throw new AuthException('invalid_manifest', 400);
        }

        return [$userId, $instanceId, $body];
    }
}
