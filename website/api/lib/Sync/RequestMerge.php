<?php

declare(strict_types=1);

namespace app\Sync;

use app\Auth\AuthException;
use app\Db\Database;
use PDO;

/**
 * Merging a change request into the main line. Only the owner merges. A request whose base is still the head merges as a
 * fast-forward: one new version holding the request's files, made on top of the head. A request made on an older version
 * is refused with stale_base until the three-way merge exists.
 */
final class RequestMerge
{
    private function __construct()
    {
    }

    /**
     * Writes the merged version and marks the request merged, atomically. The instance, then the owner, then the request
     * are locked, the order a commit uses, so a merge and a commit on one instance run one at a time.
     *
     * @return array{version: array<string, mixed>, change_request: array<string, mixed>}
     * @throws AuthException not_found (404), forbidden (403), request_closed, request_merged, stale_base or
     *                       quota_exceeded (409)
     */
    public static function merge(int $instanceId, int $requestId, int $userId): array
    {
        $versionId = Database::transaction(static function (PDO $pdo) use ($instanceId, $requestId, $userId): int {
            $instance = $pdo->prepare('SELECT owner_id, latest_version_id FROM instances WHERE id = ? FOR UPDATE');
            $instance->execute([$instanceId]);
            $row = $instance->fetch(PDO::FETCH_ASSOC);
            if ($row === false) {
                throw new AuthException('not_found', 404);
            }

            $ownerId = (int) $row['owner_id'];
            if ($ownerId !== $userId) {
                throw new AuthException('forbidden', 403);
            }
            $head = $row['latest_version_id'] === null ? null : (int) $row['latest_version_id'];

            $pdo->prepare('SELECT id FROM users WHERE id = ? FOR UPDATE')->execute([$ownerId]);

            $request = ChangeRequests::lock($pdo, $instanceId, $requestId);
            ChangeRequests::assertOpen($request);

            $base = $request['base_version_id'] === null ? null : (int) $request['base_version_id'];
            if ($base !== $head) {
                throw new AuthException('stale_base', 409);
            }

            $versionId = Uploads::writeVersion($pdo, [
                'instance_id' => $instanceId,
                'pushed_by' => $userId,
                'device_id' => null,
                'parent_version_id' => $head,
                'message' => (string) $request['title'],
                'source_request_id' => $requestId,
                'minecraft_version' => (string) $request['minecraft_version'],
                'loader' => (string) $request['loader'],
                'loader_version' => $request['loader_version'] === null ? null : (string) $request['loader_version'],
            ], self::files($pdo, $requestId));

            // The request's blobs already counted against the owner while it was open, so this only catches a plan that
            // shrank in the meantime.
            Quota::assertRoom($ownerId, 0);

            $pdo->prepare('UPDATE instances SET latest_version_id = ? WHERE id = ?')->execute([$versionId, $instanceId]);
            $pdo->prepare(
                "UPDATE change_requests
                 SET status = 'merged', merged_version_id = ?, merged_at = NOW(6), updated_at = NOW(6)
                 WHERE id = ?"
            )->execute([$versionId, $requestId]);

            return $versionId;
        });

        return [
            'version' => Versions::find($versionId),
            'change_request' => ChangeRequests::find($instanceId, $requestId),
        ];
    }

    /** @return list<array{path: string, sha256: string, size: int, mtime_ms: int}> */
    private static function files(PDO $pdo, int $requestId): array
    {
        $statement = $pdo->prepare(
            'SELECT path, sha256, size, mtime_ms FROM change_request_files WHERE request_id = ? ORDER BY path'
        );
        $statement->execute([$requestId]);

        $files = [];
        foreach ($statement->fetchAll(PDO::FETCH_ASSOC) as $row) {
            $files[] = [
                'path' => (string) $row['path'],
                'sha256' => (string) $row['sha256'],
                'size' => (int) $row['size'],
                'mtime_ms' => (int) $row['mtime_ms'],
            ];
        }

        return $files;
    }
}
