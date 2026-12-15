<?php

declare(strict_types=1);

namespace app\Sync;

use app\Auth\AuthException;
use app\Db\Database;
use app\Storage\BlobKeys;
use app\Storage\BlobStore;
use PDO;

/**
 * Removing what sync no longer needs: an old version the owner deletes, the blobs no version or change request refers to,
 * and upload sessions past their end, with the objects they wrote that no commit took. The maintenance job runs the sweeps.
 */
final class Cleanup
{
    /** How long a closed or expired upload session is kept before it is removed. */
    public const SESSION_KEEP_SECONDS = 86400;
    /** A session's manifest protects its blobs from the sweep this long past its expiry, so a late commit still finds them. */
    private const SESSION_MARGIN_SECONDS = 600;

    private function __construct()
    {
    }

    /**
     * Deletes one version of an instance. The head is never deleted, so the instance always keeps its latest state. A
     * change request made on the deleted version answers stale_base when merged.
     *
     * @throws AuthException not_found (404), version_is_head (409)
     */
    public static function deleteVersion(int $instanceId, int $versionId): void
    {
        Database::transaction(static function (PDO $pdo) use ($instanceId, $versionId): void {
            $instance = $pdo->prepare('SELECT latest_version_id FROM instances WHERE id = ? FOR UPDATE');
            $instance->execute([$instanceId]);
            $head = $instance->fetchColumn();
            if ($head === false) {
                throw new AuthException('not_found', 404);
            }
            if ($head !== null && (int) $head === $versionId) {
                throw new AuthException('version_is_head', 409);
            }

            $delete = $pdo->prepare('DELETE FROM instance_versions WHERE id = ? AND instance_id = ?');
            $delete->execute([$versionId, $instanceId]);
            if ($delete->rowCount() === 0) {
                throw new AuthException('not_found', 404);
            }
        });
    }

    /**
     * Removes upload sessions that closed or expired more than SESSION_KEEP_SECONDS ago. For a session that never
     * committed, each object it wrote that the blobs table does not list, and that still carries the session's tag, is
     * deleted: no commit proved it, and no other upload wrote it since.
     *
     * @return array{sessions: int, objects: int}
     */
    public static function expireSessions(BlobStore $store, int $limit = 100): array
    {
        $pdo = Database::pdo();
        $statement = $pdo->prepare(
            'SELECT id, status, manifest FROM upload_sessions
             WHERE expires_at < DATE_SUB(NOW(6), INTERVAL ' . self::SESSION_KEEP_SECONDS . ' SECOND)
             ORDER BY expires_at LIMIT ' . $limit
        );
        $statement->execute();

        $sessions = 0;
        $objects = 0;
        foreach ($statement->fetchAll(PDO::FETCH_ASSOC) as $session) {
            $id = (string) $session['id'];
            if ((string) $session['status'] !== 'committed') {
                $blobs = self::manifestHashes((string) $session['manifest']);
                $listed = Blobs::storedSizes($blobs);
                foreach ($blobs as $sha256) {
                    if (isset($listed[$sha256])) {
                        continue;
                    }
                    $key = BlobKeys::forSha256($sha256);
                    $head = $store->head($key);
                    if ($head !== null && $head['tag'] === $id) {
                        $store->delete($key);
                        $objects++;
                    }
                }
            }

            $pdo->prepare('DELETE FROM upload_sessions WHERE id = ?')->execute([$id]);
            $sessions++;
        }

        return ['sessions' => $sessions, 'objects' => $objects];
    }

    /**
     * Deletes blobs that no version and no change request (of any status, since a closed one may be reopened) refers to,
     * leaving any blob an upload that may still commit lists. Each row is removed under a check of its references inside
     * the transaction, and its object only after that.
     *
     * @return int The blobs deleted.
     */
    public static function sweepBlobs(BlobStore $store, int $limit = 1000): int
    {
        $pdo = Database::pdo();
        $statement = $pdo->prepare(
            'SELECT b.sha256 FROM blobs b
             WHERE NOT EXISTS (SELECT 1 FROM version_files vf WHERE vf.sha256 = b.sha256)
               AND NOT EXISTS (SELECT 1 FROM change_request_files rf WHERE rf.sha256 = b.sha256)
             LIMIT ' . $limit
        );
        $statement->execute();
        $candidates = $statement->fetchAll(PDO::FETCH_COLUMN);
        if ($candidates === []) {
            return 0;
        }

        $inFlight = array_flip(self::inFlightHashes());

        $deleted = 0;
        foreach ($candidates as $sha256) {
            $sha256 = (string) $sha256;
            if (isset($inFlight[$sha256])) {
                continue;
            }

            $removed = Database::transaction(static function (PDO $pdo) use ($sha256): bool {
                $delete = $pdo->prepare(
                    'DELETE FROM blobs WHERE sha256 = ?
                       AND NOT EXISTS (SELECT 1 FROM version_files vf WHERE vf.sha256 = ?)
                       AND NOT EXISTS (SELECT 1 FROM change_request_files rf WHERE rf.sha256 = ?)'
                );
                $delete->execute([$sha256, $sha256, $sha256]);

                return $delete->rowCount() > 0;
            });

            if ($removed) {
                $store->delete(BlobKeys::forSha256($sha256));
                $deleted++;
            }
        }

        return $deleted;
    }

    /** @return list<string> The hashes listed by upload sessions that are open or only just expired. */
    private static function inFlightHashes(): array
    {
        $statement = Database::pdo()->prepare(
            "SELECT manifest FROM upload_sessions
             WHERE status = 'open' AND expires_at > DATE_SUB(NOW(6), INTERVAL " . self::SESSION_MARGIN_SECONDS . ' SECOND)'
        );
        $statement->execute();

        $hashes = [];
        foreach ($statement->fetchAll(PDO::FETCH_COLUMN) as $manifest) {
            foreach (self::manifestHashes((string) $manifest) as $sha256) {
                $hashes[] = $sha256;
            }
        }

        return array_values(array_unique($hashes));
    }

    /** @return list<string> The distinct hashes of a stored manifest. */
    private static function manifestHashes(string $manifest): array
    {
        $files = json_decode($manifest, true);
        if (!is_array($files)) {
            return [];
        }

        $hashes = [];
        foreach ($files as $file) {
            if (is_array($file) && is_string($file['sha256'] ?? null)) {
                $hashes[] = $file['sha256'];
            }
        }

        return array_values(array_unique($hashes));
    }
}
