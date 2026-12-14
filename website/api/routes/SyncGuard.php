<?php

declare(strict_types=1);

namespace routes;

use app\Auth\AuthException;
use app\Billing\Entitlements;
use app\Friends\Gate;
use app\Sync\Access;
use Psr\Http\Message\ServerRequestInterface;

/** The checks the sync and change-request routes share: the account, the role on an instance, the plan and path ids. */
final class SyncGuard
{
    public const UPLOAD_START_LIMIT = 30;
    public const UPLOAD_WINDOW_SECONDS = 3600;
    /** Fresh upload URLs a user may ask for in UPLOAD_WINDOW_SECONDS, apart from the starts. */
    public const URL_REFRESH_LIMIT = 120;

    private function __construct()
    {
    }

    /**
     * The signed-in account. Every route runs it first, so a missing or deleted account is refused before any work.
     *
     * @throws AuthException unauthorized (401), or email_not_verified (403) when $verified is set and the email is not verified
     */
    public static function account(ServerRequestInterface $request, bool $verified = false): int
    {
        $userId = (int) $request->getAttribute('user_id');
        $user = Gate::active($userId);

        if ($verified) {
            Gate::verified($user);
        }

        return $userId;
    }

    /**
     * The user's role on the instance. Any role may read; a user with no role gets 404, so the instance is not revealed.
     *
     * @throws AuthException not_found (404)
     */
    public static function role(int $userId, int $instanceId): string
    {
        $role = Access::roleFor($userId, $instanceId);
        if ($role === null) {
            throw new AuthException('not_found', 404);
        }

        return $role;
    }

    /**
     * The role for a write that owners and editors may make.
     *
     * @throws AuthException not_found (404) or forbidden (403) for a viewer
     */
    public static function writer(int $userId, int $instanceId): string
    {
        $role = self::role($userId, $instanceId);
        if ($role === Access::VIEWER) {
            throw new AuthException('forbidden', 403);
        }

        return $role;
    }

    /**
     * Checks that the user owns the instance: only the owner writes the main line, merges, shares and deletes.
     *
     * @throws AuthException not_found (404), or forbidden (403) for an editor or viewer
     */
    public static function owner(int $userId, int $instanceId): void
    {
        if (self::role($userId, $instanceId) !== Access::OWNER) {
            throw new AuthException('forbidden', 403);
        }
    }

    /** @throws AuthException plan_required (403) when the user's plan has no storage */
    public static function assertPlan(int $userId): void
    {
        if (Entitlements::for($userId)['storage_bytes'] <= 0) {
            throw new AuthException('plan_required', 403);
        }
    }

    /**
     * A numeric id from the path. A malformed id is not found, like a missing one.
     *
     * @param array<string, mixed> $args
     * @throws AuthException not_found (404)
     */
    public static function id(array $args, string $key = 'id'): int
    {
        $id = (string) ($args[$key] ?? '');
        if (preg_match('/^[1-9][0-9]{0,18}$/D', $id) !== 1) {
            throw new AuthException('not_found', 404);
        }

        return (int) $id;
    }

    /**
     * Counts an upload start (a version or a change-request proposal) against the per-user limit. Every start that gets
     * past the account, role and plan checks counts, including one whose manifest is then refused.
     *
     * @throws AuthException rate_limited (429)
     */
    public static function limitUploadStarts(int $userId): void
    {
        Gate::limit('sync:upload:' . $userId, self::UPLOAD_START_LIMIT, self::UPLOAD_WINDOW_SECONDS);
    }

    /**
     * Counts a request for fresh upload URLs against its own per-user limit, so a slow upload does not spend the starts.
     *
     * @throws AuthException rate_limited (429)
     */
    public static function limitUrlRefreshes(int $userId): void
    {
        Gate::limit('sync:upload-urls:' . $userId, self::URL_REFRESH_LIMIT, self::UPLOAD_WINDOW_SECONDS);
    }

    /**
     * The optional device_id of an upload body.
     *
     * @param array<string, mixed> $body
     * @throws AuthException invalid_device (400) when it is not a positive integer
     */
    public static function deviceId(array $body): ?int
    {
        $deviceId = $body['device_id'] ?? null;
        if ($deviceId !== null && (!is_int($deviceId) || $deviceId < 1)) {
            throw new AuthException('invalid_device', 400);
        }

        return $deviceId;
    }
}
