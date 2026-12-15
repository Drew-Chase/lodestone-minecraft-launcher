<?php

declare(strict_types=1);

namespace app\Sync;

use app\Auth\AuthException;
use app\Db\Database;
use PDO;

/**
 * Change requests: an editor (or the owner) proposes a full snapshot of an instance, made on top of a base version, and
 * the owner merges it into the main line. A request is open, closed or merged. Its proposal arrives through an upload
 * session (Uploads::PURPOSE_REQUEST or PURPOSE_REQUEST_UPDATE), so blobs are proven the same way a version's are.
 */
final class ChangeRequests
{
    public const OPEN = 'open';
    public const CLOSED = 'closed';
    public const MERGED = 'merged';

    public const TITLE_MAX_CHARACTERS = 120;
    public const DESCRIPTION_MAX_CHARACTERS = 10000;
    public const LIST_LIMIT = 100;

    // The review counts take only current reviews: a new proposal marks the earlier ones stale.
    private const SELECT = "SELECT r.*, u.username AS author_username,
            (SELECT COUNT(*) FROM change_request_reviews v
             WHERE v.request_id = r.id AND v.stale = 0 AND v.state = 'approved') AS approvals,
            (SELECT COUNT(*) FROM change_request_reviews v
             WHERE v.request_id = r.id AND v.stale = 0 AND v.state = 'changes_requested') AS changes_requested
        FROM change_requests r
        JOIN users u ON u.id = r.author_id";

    private function __construct()
    {
    }

    /**
     * The details a request upload carries, checked. A new request needs a title; an update may change the title and the
     * description, and keeps them when they are absent. Every proposal names its base version and its game.
     *
     * @param array<string, mixed> $body
     * @return array<string, mixed>
     * @throws AuthException invalid_title, invalid_description, invalid_base_version or a GameVersion code (400)
     */
    public static function details(int $instanceId, array $body, bool $creating): array
    {
        $details = [];

        if ($creating || array_key_exists('title', $body)) {
            if (!Text::valid($body['title'] ?? null, self::TITLE_MAX_CHARACTERS)) {
                throw new AuthException('invalid_title', 400);
            }
            $details['title'] = $body['title'];
        }

        if (array_key_exists('description', $body)) {
            $description = $body['description'];
            if ($description !== null && !Text::valid($description, self::DESCRIPTION_MAX_CHARACTERS, multiline: true)) {
                throw new AuthException('invalid_description', 400);
            }
            $details['description'] = $description;
        }

        if (!array_key_exists('base_version_id', $body)) {
            throw new AuthException('invalid_base_version', 400);
        }
        $details['base_version_id'] = self::base($instanceId, $body['base_version_id']);

        return [...$details, ...GameVersion::fromBody($body)];
    }

    /**
     * The request as the API returns it.
     *
     * @return array<string, mixed>
     * @throws AuthException not_found (404) when the request is not in the instance
     */
    public static function find(int $instanceId, int $requestId): array
    {
        return self::present(self::row($instanceId, $requestId));
    }

    /**
     * The raw row of a request in an instance.
     *
     * @return array<string, mixed>
     * @throws AuthException not_found (404)
     */
    public static function row(int $instanceId, int $requestId): array
    {
        $statement = Database::pdo()->prepare(self::SELECT . ' WHERE r.id = ? AND r.instance_id = ?');
        $statement->execute([$requestId, $instanceId]);
        $row = $statement->fetch(PDO::FETCH_ASSOC);

        if ($row === false) {
            throw new AuthException('not_found', 404);
        }

        return $row;
    }

    /**
     * The newest requests first, at most LIST_LIMIT, with the given status or all of them.
     *
     * @param self::OPEN|self::CLOSED|self::MERGED|null $status
     * @return list<array<string, mixed>>
     */
    public static function list(int $instanceId, ?string $status): array
    {
        $sql = self::SELECT . ' WHERE r.instance_id = ?';
        $params = [$instanceId];
        if ($status !== null) {
            $sql .= ' AND r.status = ?';
            $params[] = $status;
        }

        $statement = Database::pdo()->prepare($sql . ' ORDER BY r.id DESC LIMIT ' . self::LIST_LIMIT);
        $statement->execute($params);

        return array_map(self::present(...), $statement->fetchAll(PDO::FETCH_ASSOC));
    }

    /**
     * Writes a new open request and its files inside a commit's transaction, and returns its id.
     *
     * @param array<string, mixed> $details From details() with $creating set.
     * @param list<array{path: string, sha256: string, size: int, mtime_ms: int}> $files
     */
    public static function open(PDO $pdo, int $instanceId, int $authorId, array $details, array $files): int
    {
        $pdo->prepare(
            'INSERT INTO change_requests
                (instance_id, author_id, title, description, status, base_version_id, minecraft_version, loader,
                 loader_version, file_count, total_bytes)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)'
        )->execute([
            $instanceId,
            $authorId,
            $details['title'],
            $details['description'] ?? null,
            self::OPEN,
            $details['base_version_id'],
            $details['minecraft_version'],
            $details['loader'],
            $details['loader_version'],
            count($files),
            Manifest::totalBytes($files),
        ]);
        $requestId = (int) $pdo->lastInsertId();

        Manifest::insertFiles($pdo, 'change_request_files', 'request_id', $requestId, $files);

        return $requestId;
    }

    /**
     * Replaces an open request's proposal inside a commit's transaction: its files, base and game, and its title and
     * description when the update names them. Comments stay. Only the request's author may do this.
     *
     * @param array<string, mixed> $details From details() without $creating, plus change_request_id.
     * @param list<array{path: string, sha256: string, size: int, mtime_ms: int}> $files
     * @throws AuthException not_found (404), forbidden (403), request_closed or request_merged (409)
     */
    public static function replace(PDO $pdo, int $instanceId, int $userId, array $details, array $files): int
    {
        $requestId = (int) ($details['change_request_id'] ?? 0);
        $row = self::lock($pdo, $instanceId, $requestId);
        self::assertAuthor($row, $userId);
        self::assertOpen($row);

        $pdo->prepare(
            'UPDATE change_requests SET
                title = ?, description = ?, base_version_id = ?, minecraft_version = ?, loader = ?, loader_version = ?,
                file_count = ?, total_bytes = ?, updated_at = NOW(6)
             WHERE id = ?'
        )->execute([
            array_key_exists('title', $details) ? $details['title'] : $row['title'],
            array_key_exists('description', $details) ? $details['description'] : $row['description'],
            $details['base_version_id'],
            $details['minecraft_version'],
            $details['loader'],
            $details['loader_version'],
            count($files),
            Manifest::totalBytes($files),
            $requestId,
        ]);

        $pdo->prepare('DELETE FROM change_request_files WHERE request_id = ?')->execute([$requestId]);
        Manifest::insertFiles($pdo, 'change_request_files', 'request_id', $requestId, $files);
        RequestReviews::markStale($pdo, $requestId);

        return $requestId;
    }

    /**
     * Refuses an update upload before it starts, when the request is not the caller's or is no longer open. The commit
     * checks again under the lock.
     *
     * @throws AuthException not_found (404), forbidden (403), request_closed or request_merged (409)
     */
    public static function assertUpdatable(int $instanceId, int $requestId, int $userId): void
    {
        $row = self::row($instanceId, $requestId);
        self::assertAuthor($row, $userId);
        self::assertOpen($row);
    }

    /**
     * Closes an open request, or reopens a closed one. The request's author or the instance's owner may do either; a
     * merged request stays merged. Asking for the state a request is already in changes nothing.
     *
     * @return array<string, mixed> The request after the change.
     * @throws AuthException not_found (404), forbidden (403), request_merged (409)
     */
    public static function setOpen(int $instanceId, int $requestId, int $userId, bool $isOwner, bool $open): array
    {
        Database::transaction(static function (PDO $pdo) use ($instanceId, $requestId, $userId, $isOwner, $open): void {
            $row = self::lock($pdo, $instanceId, $requestId);
            if (!$isOwner) {
                self::assertAuthor($row, $userId);
            }
            if ((string) $row['status'] === self::MERGED) {
                throw new AuthException('request_merged', 409);
            }

            $status = $open ? self::OPEN : self::CLOSED;
            $pdo->prepare(
                'UPDATE change_requests
                 SET status = ?, closed_at = ' . ($open ? 'NULL' : 'NOW(6)') . ', updated_at = NOW(6)
                 WHERE id = ? AND status <> ?'
            )->execute([$status, $requestId, $status]);
        });

        return self::find($instanceId, $requestId);
    }

    /**
     * Locks a request row inside the caller's transaction.
     *
     * @return array<string, mixed>
     * @throws AuthException not_found (404)
     */
    public static function lock(PDO $pdo, int $instanceId, int $requestId): array
    {
        $statement = $pdo->prepare('SELECT * FROM change_requests WHERE id = ? AND instance_id = ? FOR UPDATE');
        $statement->execute([$requestId, $instanceId]);
        $row = $statement->fetch(PDO::FETCH_ASSOC);

        if ($row === false) {
            throw new AuthException('not_found', 404);
        }

        return $row;
    }

    /**
     * @param array<string, mixed> $row
     * @throws AuthException request_closed or request_merged (409)
     */
    public static function assertOpen(array $row): void
    {
        $status = (string) $row['status'];
        if ($status === self::MERGED) {
            throw new AuthException('request_merged', 409);
        }
        if ($status === self::CLOSED) {
            throw new AuthException('request_closed', 409);
        }
    }

    /**
     * @param array<string, mixed> $row
     * @return array<string, mixed>
     */
    public static function present(array $row): array
    {
        $time = static fn (mixed $value): ?string => $value === null ? null : Times::iso((string) $value);
        $id = static fn (mixed $value): ?int => $value === null ? null : (int) $value;

        return [
            'id' => (int) $row['id'],
            'title' => (string) $row['title'],
            'description' => $row['description'] === null ? null : (string) $row['description'],
            'status' => (string) $row['status'],
            'author' => ['username' => $row['author_username'] === null ? null : (string) $row['author_username']],
            'base_version_id' => $id($row['base_version_id']),
            'minecraft_version' => (string) $row['minecraft_version'],
            'loader' => (string) $row['loader'],
            'loader_version' => $row['loader_version'] === null ? null : (string) $row['loader_version'],
            'file_count' => (int) $row['file_count'],
            'total_bytes' => (int) $row['total_bytes'],
            'merged_version_id' => $id($row['merged_version_id']),
            'reviews' => [
                'approved' => (int) ($row['approvals'] ?? 0),
                'changes_requested' => (int) ($row['changes_requested'] ?? 0),
            ],
            'created_at' => Times::iso((string) $row['created_at']),
            'updated_at' => Times::iso((string) $row['updated_at']),
            'closed_at' => $time($row['closed_at']),
            'merged_at' => $time($row['merged_at']),
        ];
    }

    /**
     * The base a proposal names: null for an instance with no version yet, or one of the instance's versions.
     *
     * @throws AuthException invalid_base_version (400)
     */
    private static function base(int $instanceId, mixed $base): ?int
    {
        if ($base === null) {
            return null;
        }

        if (!is_int($base) || $base < 1) {
            throw new AuthException('invalid_base_version', 400);
        }

        $statement = Database::pdo()->prepare('SELECT 1 FROM instance_versions WHERE id = ? AND instance_id = ?');
        $statement->execute([$base, $instanceId]);
        if ($statement->fetchColumn() === false) {
            throw new AuthException('invalid_base_version', 400);
        }

        return $base;
    }

    /**
     * @param array<string, mixed> $row
     * @throws AuthException forbidden (403)
     */
    private static function assertAuthor(array $row, int $userId): void
    {
        if ((int) $row['author_id'] !== $userId) {
            throw new AuthException('forbidden', 403);
        }
    }
}
