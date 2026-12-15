<?php

declare(strict_types=1);

namespace app\Sync;

use app\Auth\AuthException;
use app\Billing\Entitlements;
use app\Db\Database;
use app\Mail\LifecycleMail;
use app\Mail\Mailer;
use DateTimeImmutable;
use DateTimeInterface;
use DateTimeZone;
use PDO;

/**
 * Plan lapse (roadmap 0.4). An owner whose plan gives no storage, or whose account is waiting to be deleted, is frozen:
 * their instances take no new versions or change requests, and their versions stay readable. The maintenance job records
 * when it first sees a lapse (owner_lapses), emails at FIRST_NOTICE_DAYS and FINAL_NOTICE_DAYS, and deletes the owner's
 * cloud instances at GRACE_DAYS. Paying again ends the lapse. Friends keep their local copies; their mirrors stop updating
 * because no new versions arrive.
 */
final class Lapses
{
    public const GRACE_DAYS = 90;
    public const FIRST_NOTICE_DAYS = 60;
    public const FINAL_NOTICE_DAYS = 83;

    private function __construct()
    {
    }

    /** True when the owner's instances take no new versions or requests. */
    public static function frozen(int $ownerId): bool
    {
        $statement = Database::pdo()->prepare('SELECT deletion_requested_at FROM users WHERE id = ?');
        $statement->execute([$ownerId]);
        $requested = $statement->fetchColumn();
        if ($requested !== false && $requested !== null) {
            return true;
        }

        return Entitlements::for($ownerId)['storage_bytes'] <= 0;
    }

    /**
     * Whether the owner is frozen, and when their cloud instances are deleted if nothing changes: the account's purge
     * when it is waiting to be deleted, else the end of the lapse's grace, or null when the job has not seen the lapse yet.
     *
     * @return array{frozen: bool, deletes_at: ?string}
     */
    public static function state(int $ownerId): array
    {
        if (!self::frozen($ownerId)) {
            return ['frozen' => false, 'deletes_at' => null];
        }

        $statement = Database::pdo()->prepare(
            'SELECT u.deletion_purge_at, DATE_ADD(l.lapsed_at, INTERVAL ' . self::GRACE_DAYS . ' DAY) AS lapse_ends
             FROM users u LEFT JOIN owner_lapses l ON l.user_id = u.id WHERE u.id = ?'
        );
        $statement->execute([$ownerId]);
        $row = $statement->fetch(PDO::FETCH_ASSOC) ?: [];
        $times = array_filter([$row['deletion_purge_at'] ?? null, $row['lapse_ends'] ?? null]);

        return ['frozen' => true, 'deletes_at' => $times === [] ? null : self::iso((string) min($times))];
    }

    /**
     * Refuses a new version or change request on a frozen owner's instance.
     *
     * @throws AuthException instance_frozen (409)
     */
    public static function assertWritable(int $instanceId): void
    {
        if (self::frozen(Instances::ownerId($instanceId))) {
            throw new AuthException('instance_frozen', 409);
        }
    }

    /**
     * Starts a lapse for each owner of an instance who is now frozen, and ends it for each who is not, or who no longer
     * owns any instance.
     *
     * @return array{started: int, ended: int}
     */
    public static function track(): array
    {
        $pdo = Database::pdo();
        $owners = $pdo->query('SELECT DISTINCT owner_id FROM instances')->fetchAll(PDO::FETCH_COLUMN);
        $lapsed = array_map('intval', $pdo->query('SELECT user_id FROM owner_lapses')->fetchAll(PDO::FETCH_COLUMN));
        $lapsed = array_flip($lapsed);

        $started = 0;
        $ended = 0;
        $start = $pdo->prepare('INSERT IGNORE INTO owner_lapses (user_id) VALUES (?)');
        $end = $pdo->prepare('DELETE FROM owner_lapses WHERE user_id = ?');
        foreach ($owners as $owner) {
            $owner = (int) $owner;
            $frozen = self::frozen($owner);
            if ($frozen && !isset($lapsed[$owner])) {
                $start->execute([$owner]);
                $started += $start->rowCount();
            } elseif (!$frozen && isset($lapsed[$owner])) {
                $end->execute([$owner]);
                $ended++;
            }
            unset($lapsed[$owner]);
        }

        // What is left owns no instance any more.
        foreach (array_keys($lapsed) as $owner) {
            $end->execute([$owner]);
            $ended++;
        }

        return ['started' => $started, 'ended' => $ended];
    }

    /**
     * Sends the day-60 and day-83 notices that are due. An account waiting to be deleted gets none: its own email named
     * the date.
     *
     * @return int The emails sent.
     */
    public static function notify(Mailer $mailer, string $appUrl): int
    {
        $sent = 0;
        foreach ([['first_notice_at', self::FIRST_NOTICE_DAYS], ['final_notice_at', self::FINAL_NOTICE_DAYS]] as [$column, $days]) {
            $statement = Database::pdo()->prepare(
                "SELECT l.user_id, u.email, DATE_ADD(l.lapsed_at, INTERVAL " . self::GRACE_DAYS . " DAY) AS deletes_at
                 FROM owner_lapses l JOIN users u ON u.id = l.user_id
                 WHERE l.$column IS NULL AND u.deletion_requested_at IS NULL
                   AND l.lapsed_at <= DATE_SUB(NOW(6), INTERVAL $days DAY)"
            );
            $statement->execute();
            foreach ($statement->fetchAll(PDO::FETCH_ASSOC) as $row) {
                $mail = LifecycleMail::lapseNotice($appUrl, self::iso((string) $row['deletes_at']));
                $mailer->send((string) $row['email'], $mail['subject'], $mail['text'], $mail['html']);
                // The later notice also stands for an earlier one that never went out, so a long-stopped job sends one.
                $columns = $column === 'final_notice_at' ? 'first_notice_at = COALESCE(first_notice_at, NOW(6)), final_notice_at = NOW(6)' : "$column = NOW(6)";
                Database::pdo()->prepare("UPDATE owner_lapses SET $columns WHERE user_id = ?")->execute([(int) $row['user_id']]);
                $sent++;
            }
        }

        return $sent;
    }

    /**
     * Deletes the cloud instances of each owner whose lapse passed GRACE_DAYS and who is still frozen. Their blobs go with
     * the next blob sweep.
     *
     * @return int The instances deleted.
     */
    public static function expire(): int
    {
        $statement = Database::pdo()->prepare(
            'SELECT user_id FROM owner_lapses WHERE lapsed_at <= DATE_SUB(NOW(6), INTERVAL ' . self::GRACE_DAYS . ' DAY)'
        );
        $statement->execute();

        $deleted = 0;
        foreach ($statement->fetchAll(PDO::FETCH_COLUMN) as $owner) {
            $owner = (int) $owner;
            if (!self::frozen($owner)) {
                continue;
            }
            $delete = Database::pdo()->prepare('DELETE FROM instances WHERE owner_id = ?');
            $delete->execute([$owner]);
            $deleted += $delete->rowCount();
            Database::pdo()->prepare('DELETE FROM owner_lapses WHERE user_id = ?')->execute([$owner]);
        }

        return $deleted;
    }

    private static function iso(string $databaseTime): string
    {
        return (new DateTimeImmutable($databaseTime, new DateTimeZone('UTC')))->format(DateTimeInterface::ATOM);
    }
}
