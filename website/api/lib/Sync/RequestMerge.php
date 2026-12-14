<?php

declare(strict_types=1);

namespace app\Sync;

use app\Auth\AuthException;
use app\Db\Database;
use PDO;

/**
 * Merging a change request into the main line. Only the owner merges. A request whose base is still the head merges as a
 * fast-forward: one new version holding the request's files. Otherwise the base, the head and the request are merged
 * file by file (ThreeWay), and a path both sides changed differently blocks the merge until the owner keeps one side.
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
     * Returns ['conflicts' => [path, ...], 'game' => bool] and writes nothing when a conflict is left unresolved (or the
     * merge would leave no files, which a version cannot hold). Otherwise returns the version and the request.
     *
     * @param array{files: array<string, 'head'|'request'>, game: 'head'|'request'|null} $resolve
     * @return array<string, mixed>
     * @throws AuthException not_found (404), forbidden (403), request_closed, request_merged, stale_base or
     *                       quota_exceeded (409)
     */
    public static function merge(int $instanceId, int $requestId, int $userId, array $resolve): array
    {
        $result = Database::transaction(static function (PDO $pdo) use ($instanceId, $requestId, $userId, $resolve): array {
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

            $baseId = $request['base_version_id'] === null ? null : (int) $request['base_version_id'];
            $requestGame = self::gameOf($request);

            if ($baseId === $head) {
                // A fast-forward: the request is the next version as it stands.
                $files = array_values(self::listed(RequestDetail::requestFiles($requestId)));
                $game = $requestGame;
            } else {
                // A base pruned since the request was made cannot be merged against: the request must be updated.
                $base = $baseId === null ? null : self::version($pdo, $instanceId, $baseId);
                if ($baseId !== null && $base === null) {
                    throw new AuthException('stale_base', 409);
                }
                $headVersion = $head === null ? null : self::version($pdo, $instanceId, $head);

                $merged = ThreeWay::files(
                    $baseId === null ? [] : RequestDetail::versionFiles($baseId),
                    $head === null ? [] : RequestDetail::versionFiles($head),
                    RequestDetail::requestFiles($requestId),
                    $resolve['files'],
                );

                $empty = ['minecraft_version' => null, 'loader' => null, 'loader_version' => null];
                $side = ThreeWay::game($base ?? $empty, $headVersion ?? $empty, $requestGame, $resolve['game']);

                if ($merged['conflicts'] !== [] || $side === null) {
                    return ['conflicts' => $merged['conflicts'], 'game' => $side === null];
                }

                $files = $merged['files'];
                $game = $side === ThreeWay::HEAD && $headVersion !== null ? $headVersion : $requestGame;
            }

            if ($files === []) {
                return ['conflicts' => [], 'game' => false];
            }

            $versionId = Uploads::writeVersion($pdo, [
                'instance_id' => $instanceId,
                'pushed_by' => $userId,
                'device_id' => null,
                'parent_version_id' => $head,
                'message' => (string) $request['title'],
                'source_request_id' => $requestId,
                ...$game,
            ], $files);

            // The request's blobs already counted against the owner while it was open, so this only catches a plan that
            // shrank in the meantime.
            Quota::assertRoom($ownerId, 0);

            $pdo->prepare('UPDATE instances SET latest_version_id = ? WHERE id = ?')->execute([$versionId, $instanceId]);
            $pdo->prepare(
                "UPDATE change_requests
                 SET status = 'merged', merged_version_id = ?, merged_at = NOW(6), updated_at = NOW(6)
                 WHERE id = ?"
            )->execute([$versionId, $requestId]);

            return ['version_id' => $versionId];
        });

        if (!isset($result['version_id'])) {
            return $result;
        }

        return [
            'version' => Versions::find($result['version_id']),
            'change_request' => ChangeRequests::find($instanceId, $requestId),
        ];
    }

    /**
     * A version's game fields, or null when the version does not exist.
     *
     * @return array{minecraft_version: ?string, loader: ?string, loader_version: ?string}|null
     */
    private static function version(PDO $pdo, int $instanceId, int $versionId): ?array
    {
        $statement = $pdo->prepare(
            'SELECT minecraft_version, loader, loader_version FROM instance_versions WHERE id = ? AND instance_id = ?'
        );
        $statement->execute([$versionId, $instanceId]);
        $row = $statement->fetch(PDO::FETCH_ASSOC);

        return $row === false ? null : self::gameOf($row);
    }

    /**
     * @param array<string, mixed> $row
     * @return array{minecraft_version: ?string, loader: ?string, loader_version: ?string}
     */
    private static function gameOf(array $row): array
    {
        $text = static fn (mixed $value): ?string => $value === null ? null : (string) $value;

        return [
            'minecraft_version' => $text($row['minecraft_version']),
            'loader' => $text($row['loader']),
            'loader_version' => $text($row['loader_version']),
        ];
    }

    /**
     * A file map as manifest entries, in path order.
     *
     * @param array<array-key, array{sha256: string, size: int, mtime_ms: int}> $files
     * @return array<string, array{path: string, sha256: string, size: int, mtime_ms: int}>
     */
    private static function listed(array $files): array
    {
        $list = [];
        foreach ($files as $path => $file) {
            $path = (string) $path;
            $list[$path] = ['path' => $path, ...$file];
        }
        ksort($list, SORT_STRING);

        return $list;
    }
}
