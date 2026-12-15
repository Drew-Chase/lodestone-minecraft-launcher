<?php

declare(strict_types=1);

namespace app\Sync;

use app\Auth\AuthException;
use app\Db\Database;
use PDO;

/**
 * Reviews of a change request. An owner or editor other than the request's author approves it or asks for changes, with
 * an optional note. Each reviewer holds one standing review per request, replaced by their next. A new proposal marks the
 * request's reviews stale. Reviews advise: the owner's merge or close is still the decision.
 */
final class RequestReviews
{
    public const APPROVED = 'approved';
    public const CHANGES_REQUESTED = 'changes_requested';
    public const STATES = [self::APPROVED, self::CHANGES_REQUESTED];
    public const BODY_MAX_CHARACTERS = 5000;

    private function __construct()
    {
    }

    /**
     * Records the reviewer's review of an open request, replacing any earlier one.
     *
     * @return array<string, mixed> The review as the API returns it.
     * @throws AuthException invalid_review (400), not_found (404), forbidden (403) for the author,
     *                       request_closed or request_merged (409)
     */
    public static function review(int $instanceId, int $requestId, int $reviewerId, mixed $state, mixed $body): array
    {
        if (!is_string($state) || !in_array($state, self::STATES, true)) {
            throw new AuthException('invalid_review', 400);
        }
        if ($body !== null && !Text::valid($body, self::BODY_MAX_CHARACTERS, multiline: true)) {
            throw new AuthException('invalid_review', 400);
        }

        Database::transaction(static function (PDO $pdo) use ($instanceId, $requestId, $reviewerId, $state, $body): void {
            $row = ChangeRequests::lock($pdo, $instanceId, $requestId);
            if ((int) $row['author_id'] === $reviewerId) {
                throw new AuthException('forbidden', 403);
            }
            ChangeRequests::assertOpen($row);

            $pdo->prepare(
                'INSERT INTO change_request_reviews (request_id, reviewer_id, state, body) VALUES (?, ?, ?, ?)
                 ON DUPLICATE KEY UPDATE state = VALUES(state), body = VALUES(body), stale = 0, updated_at = NOW(6)'
            )->execute([$requestId, $reviewerId, $state, $body]);
        });

        foreach (self::forRequest($requestId) as $review) {
            if ($review['reviewer_id'] === $reviewerId) {
                unset($review['reviewer_id']);

                return $review;
            }
        }

        throw new AuthException('not_found', 404);
    }

    /**
     * Withdraws the reviewer's review. Withdrawing a review that is not there changes nothing.
     *
     * @throws AuthException not_found (404) when the request is not in the instance
     */
    public static function withdraw(int $instanceId, int $requestId, int $reviewerId): void
    {
        ChangeRequests::row($instanceId, $requestId);

        Database::pdo()
            ->prepare('DELETE FROM change_request_reviews WHERE request_id = ? AND reviewer_id = ?')
            ->execute([$requestId, $reviewerId]);
    }

    /** Marks every review of the request stale, inside the transaction that replaces its proposal. */
    public static function markStale(PDO $pdo, int $requestId): void
    {
        $pdo->prepare('UPDATE change_request_reviews SET stale = 1 WHERE request_id = ?')->execute([$requestId]);
    }

    /** @return list<array<string, mixed>> The request's reviews as the API returns them, oldest change first. */
    public static function list(int $requestId): array
    {
        return array_map(static function (array $review): array {
            unset($review['reviewer_id']);

            return $review;
        }, self::forRequest($requestId));
    }

    /** @return list<array<string, mixed>> Each with reviewer_id, which the API does not return. */
    private static function forRequest(int $requestId): array
    {
        $statement = Database::pdo()->prepare(
            'SELECT v.reviewer_id, v.state, v.body, v.stale, v.created_at, v.updated_at, u.username
             FROM change_request_reviews v
             JOIN users u ON u.id = v.reviewer_id
             WHERE v.request_id = ?
             ORDER BY v.updated_at, v.reviewer_id'
        );
        $statement->execute([$requestId]);

        $reviews = [];
        foreach ($statement->fetchAll(PDO::FETCH_ASSOC) as $row) {
            $reviews[] = [
                'reviewer_id' => (int) $row['reviewer_id'],
                'author' => ['username' => $row['username'] === null ? null : (string) $row['username']],
                'state' => (string) $row['state'],
                'body' => $row['body'] === null ? null : (string) $row['body'],
                'stale' => (bool) $row['stale'],
                'created_at' => Times::iso((string) $row['created_at']),
                'updated_at' => Times::iso((string) $row['updated_at']),
            ];
        }

        return $reviews;
    }
}
