<?php

declare(strict_types=1);

namespace app\Users;

use app\Auth\AuditLog;
use app\Auth\AuthException;
use app\Auth\PasswordHasher;
use app\Auth\RefreshTokens;
use app\Billing\BillingConfig;
use app\Billing\SubscriptionStore;
use app\Db\Database;
use app\Mail\LifecycleMail;
use app\Mail\Mailer;
use DateTimeImmutable;
use DateTimeInterface;
use DateTimeZone;
use PDO;
use Stripe\Exception\ExceptionInterface;

/**
 * Account deletion (roadmap 0.4). A request needs a fresh proof of identity: the password for an account that has one,
 * else a sign-in made within REAUTH_SECONDS. It cancels any live subscription at once, ends every session, disables the
 * account and schedules its purge PURGE_DAYS later. Signing in before then restores it. The purge deletes the account with
 * its instances, which takes their versions, change requests, shares and upload sessions; friendships, devices and tokens
 * go with the user row. Blobs go with the next blob sweep.
 */
final class AccountDeletion
{
    public const PURGE_DAYS = 30;
    public const REAUTH_SECONDS = 900;
    private const REQUEST_LIMIT = 5;
    private const REQUEST_WINDOW_SECONDS = 3600;

    public function __construct(
        private readonly UserRepository $users,
        private readonly PasswordHasher $hasher,
        private readonly RefreshTokens $refresh,
        private readonly AuditLog $audit,
        private readonly Mailer $mailer,
        private readonly string $appUrl,
    ) {
    }

    /**
     * Schedules the account's deletion.
     *
     * @return string When the purge runs, as ISO 8601.
     * @throws AuthException unauthorized (401), invalid_credentials (401) for a wrong password, reauth_required (403)
     *     when an account without a password last signed in too long ago, rate_limited (429), billing_failed (502)
     */
    public function request(int $userId, string $familyId, ?string $password, string $ip): string
    {
        $user = $this->users->findById($userId);
        if ($user === null || !UserRepository::isActive($user)) {
            throw new AuthException('unauthorized', 401);
        }

        \app\Friends\Gate::limit('account:delete:' . $userId, self::REQUEST_LIMIT, self::REQUEST_WINDOW_SECONDS);

        if ($user['password_hash'] !== null) {
            if ($password === null || !$this->hasher->verify($password, (string) $user['password_hash'])) {
                $this->audit->record($userId, 'account_deletion_refused', $ip);
                throw new AuthException('invalid_credentials', 401);
            }
        } elseif (!$this->signedInRecently($userId, $familyId)) {
            throw new AuthException('reauth_required', 403);
        }

        // Cancelled first: if Stripe refuses, nothing has changed and the person can try again.
        $this->cancelSubscription($userId);

        Database::transaction(function (PDO $pdo) use ($userId, $ip): void {
            $pdo->prepare(
                'UPDATE users SET deletion_requested_at = NOW(6),
                    deletion_purge_at = DATE_ADD(NOW(6), INTERVAL ' . self::PURGE_DAYS . ' DAY)
                 WHERE id = ?'
            )->execute([$userId]);
            AuditLog::recordOn($pdo, $userId, 'account_deletion_requested', $ip);
        });
        $this->refresh->revokeAllForUser($userId);

        $purgeAt = $this->purgeAt($userId);
        $mail = LifecycleMail::deletionScheduled($this->appUrl, $purgeAt);
        $this->mailer->send((string) $user['email'], $mail['subject'], $mail['text'], $mail['html']);

        return $purgeAt;
    }

    /**
     * Restores an account waiting to be deleted, called when its owner signs in. An account whose purge time has passed
     * but which the job has not reached yet is refused, as a purged one would be.
     *
     * @param array<string, mixed> $user
     * @throws AuthException unauthorized (401) when the purge time has passed
     */
    public function restoreOnSignIn(array $user, string $ip): void
    {
        if ($user['deletion_requested_at'] === null) {
            return;
        }

        $userId = (int) $user['id'];
        $restore = Database::pdo()->prepare(
            'UPDATE users SET deletion_requested_at = NULL, deletion_purge_at = NULL
             WHERE id = ? AND deletion_purge_at > NOW(6)'
        );
        $restore->execute([$userId]);
        if ($restore->rowCount() === 0) {
            throw new AuthException('unauthorized', 401);
        }

        $this->audit->record($userId, 'account_restored', $ip);
        $mail = LifecycleMail::restored($this->appUrl);
        $this->mailer->send((string) $user['email'], $mail['subject'], $mail['text'], $mail['html']);
    }

    /**
     * Purges the accounts whose purge time has passed.
     *
     * @return int The accounts purged.
     */
    public static function purge(int $limit = 100): int
    {
        $pdo = Database::pdo();
        $statement = $pdo->prepare(
            'SELECT id FROM users WHERE deletion_requested_at IS NOT NULL AND deletion_purge_at <= NOW(6)
             ORDER BY deletion_purge_at LIMIT ' . $limit
        );
        $statement->execute();

        $purged = 0;
        foreach ($statement->fetchAll(PDO::FETCH_COLUMN) as $userId) {
            $userId = (int) $userId;
            Database::transaction(static function (PDO $pdo) use ($userId): void {
                // Versions this account wrote on someone else's instance stay with that instance, credited to its owner,
                // since deleting them would break the instance's history.
                $pdo->prepare(
                    'UPDATE instance_versions v JOIN instances i ON i.id = v.instance_id
                     SET v.pushed_by = i.owner_id WHERE v.pushed_by = ? AND i.owner_id <> ?'
                )->execute([$userId, $userId]);
                $pdo->prepare('DELETE FROM instances WHERE owner_id = ?')->execute([$userId]);
                // The security log keeps what happened, without the addresses.
                $pdo->prepare('UPDATE audit_events SET ip = NULL WHERE user_id = ?')->execute([$userId]);
                $pdo->prepare('DELETE FROM users WHERE id = ? AND deletion_requested_at IS NOT NULL')->execute([$userId]);
                AuditLog::recordOn($pdo, $userId, 'account_purged', null);
            });
            $purged++;
        }

        return $purged;
    }

    private function signedInRecently(int $userId, string $familyId): bool
    {
        $statement = Database::pdo()->prepare(
            'SELECT MIN(created_at) >= DATE_SUB(NOW(6), INTERVAL ' . self::REAUTH_SECONDS . ' SECOND)
             FROM refresh_tokens WHERE family_id = ? AND user_id = ?'
        );
        $statement->execute([$familyId, $userId]);

        return (int) $statement->fetchColumn() === 1;
    }

    /** @throws AuthException billing_failed (502), billing_unavailable (503) */
    private function cancelSubscription(int $userId): void
    {
        $row = (new SubscriptionStore())->find($userId);
        if ($row === null || $row['stripe_subscription_id'] === null || !SubscriptionStore::isLive((string) $row['status'])) {
            return;
        }

        try {
            BillingConfig::client()->subscriptions->cancel((string) $row['stripe_subscription_id']);
        } catch (ExceptionInterface) {
            throw new AuthException('billing_failed', 502);
        }

        // The webhook brings the final state; the row is marked now so the plan stops at once.
        Database::pdo()->prepare("UPDATE subscriptions SET status = 'canceled', cancel_at_period_end = 0 WHERE user_id = ?")
            ->execute([$userId]);
    }

    private function purgeAt(int $userId): string
    {
        $statement = Database::pdo()->prepare('SELECT deletion_purge_at FROM users WHERE id = ?');
        $statement->execute([$userId]);

        return (new DateTimeImmutable((string) $statement->fetchColumn(), new DateTimeZone('UTC')))->format(DateTimeInterface::ATOM);
    }
}
