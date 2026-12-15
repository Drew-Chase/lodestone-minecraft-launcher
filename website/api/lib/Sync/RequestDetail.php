<?php

declare(strict_types=1);

namespace app\Sync;

use app\Auth\AuthException;
use app\Db\Database;
use app\Storage\BlobKeys;
use app\Storage\BlobStore;
use PDO;

/**
 * One change request as a reviewer reads it: the request, its files with presigned downloads, what it changes against its
 * base and against the current head, and its comments.
 */
final class RequestDetail
{
    public const URL_TTL_SECONDS = 900;
    public const COMMENT_MAX_CHARACTERS = 5000;

    private function __construct()
    {
    }

    /**
     * @return array<string, mixed>
     * @throws AuthException not_found (404)
     */
    public static function show(int $instanceId, int $requestId, BlobStore $store): array
    {
        $request = ChangeRequests::find($instanceId, $requestId);

        $files = self::requestFiles($requestId);

        $head = Database::pdo()->prepare('SELECT latest_version_id FROM instances WHERE id = ?');
        $head->execute([$instanceId]);
        $headId = $head->fetchColumn();
        $headId = $headId === false || $headId === null ? null : (int) $headId;
        $baseId = $request['base_version_id'];

        $base = $baseId === null ? [] : self::versionFiles($baseId);
        $stale = $baseId !== $headId;

        $list = [];
        foreach ($files as $path => $file) {
            // A path of digits only is an integer key in a PHP array.
            $path = (string) $path;
            $list[] = [
                'path' => $path,
                'sha256' => $file['sha256'],
                'size' => $file['size'],
                'mtime_ms' => $file['mtime_ms'],
                'url' => $store->presignGet(BlobKeys::forSha256($file['sha256']), self::URL_TTL_SECONDS, basename($path)),
            ];
        }

        return [
            'change_request' => $request,
            'files' => $list,
            'stale' => $stale,
            'diff' => [
                'base' => self::diff($base, $files),
                'head' => $stale ? self::diff($headId === null ? [] : self::versionFiles($headId), $files) : null,
            ],
            'comments' => self::comments($requestId),
            'reviews' => RequestReviews::list($requestId),
        ];
    }

    /**
     * What $to changes against $from: paths only in $to are added, paths in both with other bytes are changed, and paths
     * only in $from are removed. Each entry is {path, sha256, size}, from $from for a removed path. Lists are path-sorted.
     *
     * @param array<string, array{sha256: string, size: int}> $from
     * @param array<string, array{sha256: string, size: int}> $to
     * @return array{added: list<array<string, mixed>>, changed: list<array<string, mixed>>, removed: list<array<string, mixed>>}
     */
    public static function diff(array $from, array $to): array
    {
        $diff = ['added' => [], 'changed' => [], 'removed' => []];

        foreach ($to as $path => $file) {
            $path = (string) $path;
            if (!isset($from[$path])) {
                $diff['added'][] = ['path' => $path, 'sha256' => $file['sha256'], 'size' => $file['size']];
            } elseif ($from[$path]['sha256'] !== $file['sha256']) {
                $diff['changed'][] = ['path' => $path, 'sha256' => $file['sha256'], 'size' => $file['size']];
            }
        }

        foreach ($from as $path => $file) {
            $path = (string) $path;
            if (!isset($to[$path])) {
                $diff['removed'][] = ['path' => $path, 'sha256' => $file['sha256'], 'size' => $file['size']];
            }
        }

        foreach ($diff as $kind => $entries) {
            usort($entries, static fn (array $a, array $b): int => strcmp($a['path'], $b['path']));
            $diff[$kind] = $entries;
        }

        return $diff;
    }

    /**
     * Adds a comment by any account with a role on the instance.
     *
     * @return array<string, mixed>
     * @throws AuthException not_found (404), invalid_comment (400)
     */
    public static function comment(int $instanceId, int $requestId, int $userId, mixed $body): array
    {
        if (!Text::valid($body, self::COMMENT_MAX_CHARACTERS, multiline: true)) {
            throw new AuthException('invalid_comment', 400);
        }

        ChangeRequests::row($instanceId, $requestId);

        $pdo = Database::pdo();
        $pdo->prepare('INSERT INTO change_request_comments (request_id, author_id, body) VALUES (?, ?, ?)')
            ->execute([$requestId, $userId, $body]);
        $commentId = (int) $pdo->lastInsertId();

        foreach (self::comments($requestId) as $comment) {
            if ($comment['id'] === $commentId) {
                return $comment;
            }
        }

        throw new AuthException('not_found', 404);
    }

    /**
     * Replaces the body of a comment. Only its author may, while the request exists.
     *
     * @return array<string, mixed>
     * @throws AuthException not_found (404), forbidden (403), invalid_comment (400)
     */
    public static function editComment(int $instanceId, int $requestId, int $commentId, int $userId, mixed $body): array
    {
        if (!Text::valid($body, self::COMMENT_MAX_CHARACTERS, multiline: true)) {
            throw new AuthException('invalid_comment', 400);
        }

        ChangeRequests::row($instanceId, $requestId);
        if (self::commentAuthor($requestId, $commentId) !== $userId) {
            throw new AuthException('forbidden', 403);
        }

        Database::pdo()
            ->prepare('UPDATE change_request_comments SET body = ?, updated_at = CURRENT_TIMESTAMP(6) WHERE id = ?')
            ->execute([$body, $commentId]);

        foreach (self::comments($requestId) as $comment) {
            if ($comment['id'] === $commentId) {
                return $comment;
            }
        }

        throw new AuthException('not_found', 404);
    }

    /**
     * Deletes a comment. Its author may, and so may the instance's owner, who keeps the discussion on their instance in order.
     *
     * @throws AuthException not_found (404), forbidden (403)
     */
    public static function deleteComment(int $instanceId, int $requestId, int $commentId, int $userId, bool $owner): void
    {
        ChangeRequests::row($instanceId, $requestId);
        if (!$owner && self::commentAuthor($requestId, $commentId) !== $userId) {
            throw new AuthException('forbidden', 403);
        }

        Database::pdo()->prepare('DELETE FROM change_request_comments WHERE id = ? AND request_id = ?')->execute([$commentId, $requestId]);
    }

    /**
     * The author of the request's comment `commentId`.
     *
     * @throws AuthException not_found (404) when the request has no such comment
     */
    private static function commentAuthor(int $requestId, int $commentId): int
    {
        $statement = Database::pdo()->prepare('SELECT author_id FROM change_request_comments WHERE id = ? AND request_id = ?');
        $statement->execute([$commentId, $requestId]);
        $author = $statement->fetchColumn();
        if ($author === false) {
            throw new AuthException('not_found', 404);
        }

        return (int) $author;
    }

    /** @return list<array<string, mixed>> Oldest first. */
    private static function comments(int $requestId): array
    {
        $statement = Database::pdo()->prepare(
            'SELECT c.id, c.body, c.created_at, c.updated_at, u.username
             FROM change_request_comments c
             JOIN users u ON u.id = c.author_id
             WHERE c.request_id = ?
             ORDER BY c.id'
        );
        $statement->execute([$requestId]);

        $comments = [];
        foreach ($statement->fetchAll(PDO::FETCH_ASSOC) as $row) {
            $comments[] = [
                'id' => (int) $row['id'],
                'author' => ['username' => $row['username'] === null ? null : (string) $row['username']],
                'body' => (string) $row['body'],
                'created_at' => Times::iso((string) $row['created_at']),
                'updated_at' => Times::iso((string) $row['updated_at']),
            ];
        }

        return $comments;
    }

    /** @return array<string, array{sha256: string, size: int, mtime_ms: int}> A version's files, keyed by path. */
    public static function versionFiles(int $versionId): array
    {
        return self::fileMap('SELECT path, sha256, size, mtime_ms FROM version_files WHERE version_id = ?', $versionId);
    }

    /** @return array<string, array{sha256: string, size: int, mtime_ms: int}> A request's files, keyed by path. */
    public static function requestFiles(int $requestId): array
    {
        return self::fileMap(
            'SELECT path, sha256, size, mtime_ms FROM change_request_files WHERE request_id = ? ORDER BY path',
            $requestId,
        );
    }

    /** @return array<string, array{sha256: string, size: int, mtime_ms: int}> Keyed by path. */
    private static function fileMap(string $sql, int $id): array
    {
        $statement = Database::pdo()->prepare($sql);
        $statement->execute([$id]);

        $files = [];
        foreach ($statement->fetchAll(PDO::FETCH_ASSOC) as $row) {
            $files[(string) $row['path']] = [
                'sha256' => (string) $row['sha256'],
                'size' => (int) $row['size'],
                'mtime_ms' => (int) $row['mtime_ms'],
            ];
        }

        return $files;
    }
}
