<?php

declare(strict_types=1);

namespace app\Sync;

use app\Auth\AuthException;
use app\Db\Database;
use app\Storage\BlobKeys;
use app\Storage\BlobStore;
use PDO;

/**
 * Upload sessions: a client begins one with its manifest, PUTs the blobs the owner does not already hold, then commits.
 * A commit writes only when every blob it needs is proven stored by this session. What it writes is the session's
 * purpose: a version on the main line, a new change request, or a new proposal for an open request.
 */
final class Uploads
{
    public const SESSION_SECONDS = 3600;
    public const URL_TTL_SECONDS = 900;

    public const PURPOSE_VERSION = 'version';
    public const PURPOSE_REQUEST = 'request';
    public const PURPOSE_REQUEST_UPDATE = 'request_update';

    private function __construct()
    {
    }

    /**
     * Starts a session for a validated manifest. A blob the owner already holds needs no upload. Every other blob gets a
     * presigned PUT, even when the store already has its bytes, since a stored object does not show who wrote it.
     *
     * $details is what the commit writes besides the files: the game fields and message for a version, and for a request
     * also its title, description, base version and (for an update) its id. The caller has checked them.
     *
     * @param list<array{path: string, sha256: string, size: int, mtime_ms: int}> $files
     * @param array<string, mixed> $details
     * @return array{upload_id: string, expires_at: string, reused: int, uploads: list<array<string, mixed>>}
     * @throws AuthException invalid_device (400), invalid_manifest (400), quota_exceeded (409)
     */
    public static function begin(
        int $userId,
        int $instanceId,
        array $files,
        ?int $deviceId,
        BlobStore $store,
        string $purpose = self::PURPOSE_VERSION,
        array $details = [],
    ): array {
        $ownerId = Instances::ownerId($instanceId);

        if ($deviceId !== null) {
            self::assertDevice($userId, $deviceId);
        }

        $blobs = Manifest::blobs($files);
        $owned = Blobs::referencedBy($ownerId, array_keys($blobs));

        $missing = [];
        $neededBytes = 0;
        foreach ($blobs as $sha256 => $size) {
            if (isset($owned[$sha256])) {
                // The owner holds these bytes at one size, so a different size means a bad manifest.
                if ($owned[$sha256] !== $size) {
                    throw new AuthException('invalid_manifest', 400);
                }

                continue;
            }

            $missing[$sha256] = $size;
            $neededBytes += $size;
        }

        Quota::assertRoom($ownerId, $neededBytes);

        $id = bin2hex(random_bytes(16));

        // Presigned before the session is written, so a failure here leaves no open session behind.
        $uploads = self::presign($store, $missing, $id);

        $pdo = Database::pdo();

        $insert = $pdo->prepare(
            'INSERT INTO upload_sessions
                (id, instance_id, user_id, device_id, manifest, file_count, total_bytes, status, purpose, details, expires_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, DATE_ADD(NOW(6), INTERVAL ' . self::SESSION_SECONDS . ' SECOND))'
        );
        $insert->execute([
            $id,
            $instanceId,
            $userId,
            $deviceId,
            json_encode($files, JSON_THROW_ON_ERROR),
            count($files),
            Manifest::totalBytes($files),
            'open',
            $purpose,
            json_encode((object) $details, JSON_THROW_ON_ERROR),
        ]);

        $expires = $pdo->prepare('SELECT expires_at FROM upload_sessions WHERE id = ?');
        $expires->execute([$id]);

        return [
            'upload_id' => $id,
            'expires_at' => Times::iso((string) $expires->fetchColumn()),
            'reused' => count($owned),
            'uploads' => $uploads,
        ];
    }

    /**
     * The base_version_id of a version upload: the head the client last pulled or pushed, or null on an instance with no
     * version. It must be the current head, so a push never overwrites a version the client has not seen.
     *
     * @param array<string, mixed> $body
     * @throws AuthException invalid_base_version (400) when the key is missing or not null or a positive integer,
     *                       version_conflict (409) when it is not the current head
     */
    public static function assertBase(int $instanceId, array $body): ?int
    {
        if (!array_key_exists('base_version_id', $body)) {
            throw new AuthException('invalid_base_version', 400);
        }

        $base = $body['base_version_id'];
        if ($base !== null && (!is_int($base) || $base < 1)) {
            throw new AuthException('invalid_base_version', 400);
        }

        if ($base !== Instances::head($instanceId)) {
            throw new AuthException('version_conflict', 409);
        }

        return $base;
    }

    /**
     * Commits a session. Returns ['missing' => [sha256, ...]] when a blob is not proven stored by this session, and leaves
     * the session open. Otherwise writes what the session is for and returns ['purpose' => ..., 'version' => ...] or
     * ['purpose' => ..., 'change_request' => ...].
     *
     * @return array<string, mixed>
     * @throws AuthException not_found (404), upload_expired (410), upload_committed (409), quota_exceeded (409),
     *                       invalid_manifest (400), forbidden (403) for a version session whose committer is not the owner,
     *                       version_conflict (409) when the head moved since a version upload began,
     *                       and for requests forbidden (403), request_closed or request_merged (409)
     */
    public static function commit(int $userId, int $instanceId, string $uploadId, BlobStore $store): array
    {
        $statement = Database::pdo()->prepare(
            'SELECT user_id, status, manifest, (expires_at <= NOW(6)) AS expired
             FROM upload_sessions WHERE id = ? AND instance_id = ?'
        );
        $statement->execute([$uploadId, $instanceId]);
        $session = $statement->fetch(PDO::FETCH_ASSOC);

        // A session another user started is reported as absent, so its id reveals nothing.
        if ($session === false || (int) $session['user_id'] !== $userId) {
            throw new AuthException('not_found', 404);
        }
        self::assertOpen($session);

        $files = self::decode((string) $session['manifest']);
        $blobs = Manifest::blobs($files);

        $missing = self::missing(Instances::ownerId($instanceId), $uploadId, $blobs, $store);
        if ($missing !== []) {
            return ['missing' => $missing];
        }

        return Database::transaction(
            static fn (PDO $pdo): array => self::record($pdo, $userId, $instanceId, $uploadId, $files, $blobs)
        );
    }

    /**
     * Writes the rows a version needs and returns its id: the version, then its files. The caller holds the instance lock
     * and moves the instance's latest version.
     *
     * @param array{instance_id: int, pushed_by: int, device_id: ?int, parent_version_id: ?int, message: ?string,
     *              source_request_id: ?int, minecraft_version: ?string, loader: ?string, loader_version: ?string} $version
     * @param list<array{path: string, sha256: string, size: int, mtime_ms: int}> $files
     */
    public static function writeVersion(PDO $pdo, array $version, array $files): int
    {
        $pdo->prepare(
            'INSERT INTO instance_versions
                (instance_id, pushed_by, device_id, file_count, total_bytes, minecraft_version, loader, loader_version,
                 parent_version_id, message, source_request_id)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)'
        )->execute([
            $version['instance_id'],
            $version['pushed_by'],
            $version['device_id'],
            count($files),
            Manifest::totalBytes($files),
            $version['minecraft_version'],
            $version['loader'],
            $version['loader_version'],
            $version['parent_version_id'],
            $version['message'],
            $version['source_request_id'],
        ]);
        $versionId = (int) $pdo->lastInsertId();

        Manifest::insertFiles($pdo, 'version_files', 'version_id', $versionId, $files);

        return $versionId;
    }

    /**
     * Writes what the session is for inside the caller's transaction. The instance row, then the owner, then the session
     * are locked, always in that order, so commits for one owner run one at a time and the quota check sees the latest
     * state.
     *
     * @param list<array{path: string, sha256: string, size: int, mtime_ms: int}> $files
     * @param array<string, int> $blobs
     * @return array<string, mixed>
     * @throws AuthException invalid_manifest (400) when a stored blob has another size, quota_exceeded (409)
     */
    private static function record(
        PDO $pdo,
        int $userId,
        int $instanceId,
        string $uploadId,
        array $files,
        array $blobs,
    ): array {
        $instance = $pdo->prepare('SELECT owner_id, latest_version_id FROM instances WHERE id = ? FOR UPDATE');
        $instance->execute([$instanceId]);
        $row = $instance->fetch(PDO::FETCH_ASSOC);
        if ($row === false) {
            throw new AuthException('not_found', 404);
        }
        $ownerId = (int) $row['owner_id'];
        $head = $row['latest_version_id'] === null ? null : (int) $row['latest_version_id'];

        $pdo->prepare('SELECT id FROM users WHERE id = ? FOR UPDATE')->execute([$ownerId]);
        // A plan that lapsed, or an account deletion asked for, since the upload began stops it here.
        if (Lapses::frozen($ownerId)) {
            throw new AuthException('instance_frozen', 409);
        }

        $lock = $pdo->prepare(
            'SELECT device_id, status, purpose, details, (expires_at <= NOW(6)) AS expired
             FROM upload_sessions WHERE id = ? AND instance_id = ? FOR UPDATE'
        );
        $lock->execute([$uploadId, $instanceId]);
        $session = $lock->fetch(PDO::FETCH_ASSOC);
        if ($session === false) {
            throw new AuthException('not_found', 404);
        }
        self::assertOpen($session);

        self::storeBlobs($pdo, $blobs);

        /** @var array<string, mixed> $details */
        $details = json_decode((string) ($session['details'] ?? '{}'), true, 512, JSON_THROW_ON_ERROR) ?? [];
        $purpose = (string) $session['purpose'];

        // Only the owner writes the main line. Checked under the lock, so a version session an editor opened before this
        // rule, or before losing ownership, cannot land.
        if ($purpose === self::PURPOSE_VERSION && $ownerId !== $userId) {
            throw new AuthException('forbidden', 403);
        }

        // The head may have moved since the upload began (a merge or another push). The session stays open, so the
        // client can pull and begin again.
        if ($purpose === self::PURPOSE_VERSION && ($details['base_version_id'] ?? null) !== $head) {
            throw new AuthException('version_conflict', 409);
        }

        $result = match ($purpose) {
            self::PURPOSE_REQUEST => ['change_request_id' => ChangeRequests::open($pdo, $instanceId, $userId, $details, $files)],
            self::PURPOSE_REQUEST_UPDATE => ['change_request_id' => ChangeRequests::replace($pdo, $instanceId, $userId, $details, $files)],
            default => ['version_id' => self::writeVersion($pdo, [
                'instance_id' => $instanceId,
                'pushed_by' => $userId,
                'device_id' => $session['device_id'] === null ? null : (int) $session['device_id'],
                'parent_version_id' => $head,
                'message' => $details['message'] ?? null,
                'source_request_id' => null,
                'minecraft_version' => $details['minecraft_version'] ?? null,
                'loader' => $details['loader'] ?? null,
                'loader_version' => $details['loader_version'] ?? null,
            ], $files)],
        };

        // Checked once the rows are in, so the total counts every blob this commit newly holds, including one another
        // user's upload put in the store. An excess rolls the whole commit back.
        Quota::assertRoom($ownerId, 0);

        if (isset($result['version_id'])) {
            $pdo->prepare('UPDATE instances SET latest_version_id = ? WHERE id = ?')
                ->execute([$result['version_id'], $instanceId]);
        }

        // The conditional update is the final guard: if it changes no row, another commit has already finished.
        $close = $pdo->prepare("UPDATE upload_sessions SET status = 'committed' WHERE id = ? AND status = 'open'");
        $close->execute([$uploadId]);
        if ($close->rowCount() !== 1) {
            throw new AuthException('upload_committed', 409);
        }

        if (isset($result['version_id'])) {
            return ['purpose' => $purpose, 'version' => Versions::find($result['version_id'])];
        }

        return ['purpose' => $purpose, 'change_request' => ChangeRequests::find($instanceId, $result['change_request_id'])];
    }

    /**
     * Fresh presigned PUTs for an open session's blobs that are not yet proven stored by it. A PUT URL lasts
     * URL_TTL_SECONDS and the session SESSION_SECONDS, so a slow upload asks for new URLs instead of beginning again,
     * which would make every blob already sent go up a second time under the new session's tag.
     *
     * @return array{expires_at: string, uploads: list<array<string, mixed>>}
     * @throws AuthException not_found (404), upload_committed (409), upload_expired (410)
     */
    public static function freshUrls(int $userId, int $instanceId, string $uploadId, BlobStore $store): array
    {
        $statement = Database::pdo()->prepare(
            'SELECT user_id, status, manifest, expires_at, (expires_at <= NOW(6)) AS expired
             FROM upload_sessions WHERE id = ? AND instance_id = ?'
        );
        $statement->execute([$uploadId, $instanceId]);
        $session = $statement->fetch(PDO::FETCH_ASSOC);

        if ($session === false || (int) $session['user_id'] !== $userId) {
            throw new AuthException('not_found', 404);
        }
        self::assertOpen($session);

        $blobs = Manifest::blobs(self::decode((string) $session['manifest']));
        $remaining = [];
        foreach (self::missing(Instances::ownerId($instanceId), $uploadId, $blobs, $store) as $sha256) {
            $remaining[$sha256] = $blobs[$sha256];
        }

        return [
            'expires_at' => Times::iso((string) $session['expires_at']),
            'uploads' => self::presign($store, $remaining, $uploadId),
        ];
    }

    /**
     * A presigned PUT for each blob. Each carries the session id as its tag, which is how a commit tells this session's
     * write from any other write of the same blob.
     *
     * @param array<string, int> $blobs sha256 => size
     * @return list<array{sha256: string, size: int, url: string, headers: array<string, string>}>
     */
    private static function presign(BlobStore $store, array $blobs, string $uploadId): array
    {
        $uploads = [];
        foreach ($blobs as $sha256 => $size) {
            $signed = $store->presignPut(
                BlobKeys::forSha256($sha256),
                $size,
                BlobKeys::base64Digest($sha256),
                $uploadId,
                self::URL_TTL_SECONDS,
            );

            $uploads[] = [
                'sha256' => $sha256,
                'size' => $size,
                'url' => $signed['url'],
                'headers' => $signed['headers'],
            ];
        }

        return $uploads;
    }

    /**
     * Adds the session's blobs to the blobs table. A digest names one set of bytes, so a manifest that disagrees with the
     * table about a blob's size is refused.
     *
     * @param array<string, int> $blobs
     * @throws AuthException invalid_manifest (400)
     */
    private static function storeBlobs(PDO $pdo, array $blobs): void
    {
        $stored = Blobs::storedSizes(array_keys($blobs));
        $insertBlob = $pdo->prepare('INSERT INTO blobs (sha256, size) VALUES (?, ?) ON DUPLICATE KEY UPDATE size = size');
        foreach ($blobs as $sha256 => $size) {
            if (!isset($stored[$sha256])) {
                $insertBlob->execute([$sha256, $size]);
            } elseif ($stored[$sha256] !== $size) {
                throw new AuthException('invalid_manifest', 400);
            }
        }
    }

    /**
     * The blobs this commit needs that are not proven stored by this session. A blob the owner already holds is proven.
     * Any other blob must be an object whose checksum and size match and whose last write carried this session's tag.
     * The tag is what proves the client had the bytes: an object another user wrote has a different tag, however well it matches.
     *
     * @param array<string, int> $blobs
     * @return list<string>
     */
    private static function missing(int $ownerId, string $uploadId, array $blobs, BlobStore $store): array
    {
        $owned = Blobs::referencedBy($ownerId, array_keys($blobs));

        $missing = [];
        foreach ($blobs as $sha256 => $size) {
            if (isset($owned[$sha256])) {
                continue;
            }

            $head = $store->head(BlobKeys::forSha256($sha256));

            // A missing checksum or tag counts as a mismatch, since the object cannot be shown to match.
            if (
                $head === null
                || $head['size'] !== $size
                || $head['sha256'] !== BlobKeys::base64Digest($sha256)
                || $head['tag'] !== $uploadId
            ) {
                $missing[] = $sha256;
            }
        }

        return $missing;
    }

    /**
     * @param array<string, mixed> $session A row with status and expired (1 when past expires_at).
     * @throws AuthException upload_committed (409) or upload_expired (410)
     */
    private static function assertOpen(array $session): void
    {
        if ((string) $session['status'] === 'committed') {
            throw new AuthException('upload_committed', 409);
        }

        if ((int) $session['expired'] === 1) {
            throw new AuthException('upload_expired', 410);
        }
    }

    /** @return list<array{path: string, sha256: string, size: int, mtime_ms: int}> */
    private static function decode(string $json): array
    {
        /** @var list<array{path: string, sha256: string, size: int, mtime_ms: int}> $files */
        $files = json_decode($json, true, 512, JSON_THROW_ON_ERROR);

        return $files;
    }

    /** @throws AuthException invalid_device (400) when the device is not an active device of the user */
    private static function assertDevice(int $userId, int $deviceId): void
    {
        $statement = Database::pdo()->prepare(
            'SELECT 1 FROM devices WHERE id = ? AND user_id = ? AND revoked_at IS NULL'
        );
        $statement->execute([$deviceId, $userId]);

        if ($statement->fetchColumn() === false) {
            throw new AuthException('invalid_device', 400);
        }
    }
}
