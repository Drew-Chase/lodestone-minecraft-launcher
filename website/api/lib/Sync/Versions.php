<?php

declare(strict_types=1);

namespace app\Sync;

use app\Auth\AuthException;
use app\Db\Database;
use app\Storage\BlobKeys;
use app\Storage\BlobStore;
use PDO;

/** Version history of an instance: the list, the latest version and one version, with presigned downloads. */
final class Versions
{
    public const LIST_LIMIT = 100;
    public const URL_TTL_SECONDS = 900;

    /** The version columns a summary reads, for a query that names the version table `v`. */
    public const COLUMNS = 'v.id, v.created_at, v.file_count, v.total_bytes, v.minecraft_version, v.loader,
        v.loader_version, v.parent_version_id, v.message, v.source_request_id';

    private const SUMMARY = 'SELECT ' . self::COLUMNS . ', u.username AS pusher
        FROM instance_versions v
        JOIN users u ON u.id = v.pushed_by';

    private function __construct()
    {
    }

    /**
     * The newest versions first, at most LIST_LIMIT of them.
     *
     * @return list<array<string, mixed>>
     */
    public static function list(int $instanceId): array
    {
        $statement = Database::pdo()->prepare(
            self::SUMMARY . ' WHERE v.instance_id = ? ORDER BY v.id DESC LIMIT ' . self::LIST_LIMIT
        );
        $statement->execute([$instanceId]);

        $versions = [];
        foreach ($statement->fetchAll(PDO::FETCH_ASSOC) as $row) {
            $versions[] = self::fromRow($row);
        }

        return $versions;
    }

    /**
     * The latest version with its files, or null when the instance has no version yet.
     *
     * @return array{version: array<string, mixed>, files: list<array<string, mixed>>}|null
     */
    public static function latest(int $instanceId, BlobStore $store): ?array
    {
        $statement = Database::pdo()->prepare('SELECT latest_version_id FROM instances WHERE id = ?');
        $statement->execute([$instanceId]);
        $latest = $statement->fetchColumn();

        if ($latest === false || $latest === null) {
            return null;
        }

        return self::detail($instanceId, (int) $latest, $store);
    }

    /**
     * @return array{version: array<string, mixed>, files: list<array<string, mixed>>}|null null when the version is not in the instance
     */
    public static function one(int $instanceId, int $versionId, BlobStore $store): ?array
    {
        return self::detail($instanceId, $versionId, $store);
    }

    /**
     * One version as the API returns it, read on the caller's connection. Used right after a version is written.
     *
     * @return array<string, mixed>
     * @throws AuthException not_found (404) when the version does not exist
     */
    public static function find(int $versionId): array
    {
        $statement = Database::pdo()->prepare(self::SUMMARY . ' WHERE v.id = ?');
        $statement->execute([$versionId]);
        $row = $statement->fetch(PDO::FETCH_ASSOC);

        if ($row === false) {
            throw new AuthException('not_found', 404);
        }

        return self::fromRow($row);
    }

    /**
     * A version as the API returns it, from a row whose keys carry $prefix: id, created_at, file_count, total_bytes,
     * minecraft_version, loader, loader_version, parent_version_id, message, source_request_id and pusher (the username of
     * the account that pushed or merged it). Versions written before the game fields existed return them as null.
     *
     * @param array<string, mixed> $row
     * @return array<string, mixed>
     */
    public static function summary(array $row, string $prefix = ''): array
    {
        $text = static fn (string $key): ?string => $row[$prefix . $key] === null ? null : (string) $row[$prefix . $key];
        $id = static fn (string $key): ?int => $row[$prefix . $key] === null ? null : (int) $row[$prefix . $key];

        return [
            'id' => (int) $row[$prefix . 'id'],
            'created_at' => Times::iso((string) $row[$prefix . 'created_at']),
            'file_count' => (int) $row[$prefix . 'file_count'],
            'total_bytes' => (int) $row[$prefix . 'total_bytes'],
            'pushed_by' => $text('pusher'),
            'minecraft_version' => $text('minecraft_version'),
            'loader' => $text('loader'),
            'loader_version' => $text('loader_version'),
            'parent_version_id' => $id('parent_version_id'),
            'message' => $text('message'),
            'source_request_id' => $id('source_request_id'),
        ];
    }

    /**
     * @return array{version: array<string, mixed>, files: list<array<string, mixed>>}|null
     */
    private static function detail(int $instanceId, int $versionId, BlobStore $store): ?array
    {
        $statement = Database::pdo()->prepare(self::SUMMARY . ' WHERE v.id = ? AND v.instance_id = ?');
        $statement->execute([$versionId, $instanceId]);
        $row = $statement->fetch(PDO::FETCH_ASSOC);

        if ($row === false) {
            return null;
        }

        $files = Database::pdo()->prepare(
            'SELECT path, sha256, size, mtime_ms FROM version_files WHERE version_id = ? ORDER BY path'
        );
        $files->execute([$versionId]);

        $list = [];
        foreach ($files->fetchAll(PDO::FETCH_ASSOC) as $file) {
            $sha256 = (string) $file['sha256'];
            $list[] = [
                'path' => (string) $file['path'],
                'sha256' => $sha256,
                'size' => (int) $file['size'],
                'mtime_ms' => (int) $file['mtime_ms'],
                'url' => $store->presignGet(
                    BlobKeys::forSha256($sha256),
                    self::URL_TTL_SECONDS,
                    basename((string) $file['path']),
                ),
            ];
        }

        return ['version' => self::fromRow($row), 'files' => $list];
    }

    /**
     * @param array<string, mixed> $row
     * @return array<string, mixed>
     */
    private static function fromRow(array $row): array
    {
        return self::summary($row);
    }
}
