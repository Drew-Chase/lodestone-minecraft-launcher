<?php

declare(strict_types=1);

namespace tests\Http;

use app\Storage\BlobStores;
use tests\Storage\FakeBlobStore;
use tests\Support\DatabaseTestCase;
use tests\Sync\SyncFixtures;

/** HTTP behaviour of /api/instances/{id}/change-requests/{requestId}/reviews: approvals and requests for changes. */
final class RequestReviewRouteTest extends DatabaseTestCase
{
    use SyncFixtures;
    use SyncCalls;

    private int $owner;
    private int $editor;
    private int $second;
    private int $viewer;
    private int $instance;
    /** @var array<string, mixed> */
    private array $base;

    protected function setUp(): void
    {
        parent::setUp();

        $this->blobs = new FakeBlobStore();
        BlobStores::use($this->blobs);

        $this->owner = $this->member('ada@example.test', 'Ada_L', true, 'solo');
        $this->editor = $this->member('grace@example.test', 'Grace', true, 'solo');
        $this->second = $this->member('alan@example.test', 'Alan', true, 'solo');
        $this->viewer = $this->member('linus@example.test', 'Linus', true, 'solo');
        $this->instance = $this->instance($this->owner);
        $this->share($this->instance, $this->editor, 'editor');
        $this->share($this->instance, $this->second, 'editor');
        $this->share($this->instance, $this->viewer, 'viewer');

        $this->base = $this->pushVersion($this->instance, $this->owner, [$this->file('mods/a.jar', 'a', 10)]);
    }

    protected function tearDown(): void
    {
        BlobStores::use(null);

        parent::tearDown();
    }

    public function test_an_owner_or_editor_reviews_and_a_new_review_replaces_theirs(): void
    {
        $request = $this->openRequest();

        $first = $this->call('POST', $this->path($request), ['state' => 'changes_requested', 'body' => 'Drop b.txt'], as: $this->owner);
        $this->assertSame(200, $first->getStatusCode(), (string) $first->getBody());
        $review = $this->body($first)['review'];
        self::assertSame(['username' => 'Ada_L'], $review['author']);
        self::assertSame('changes_requested', $review['state']);
        self::assertSame('Drop b.txt', $review['body']);
        self::assertFalse($review['stale']);

        $this->call('POST', $this->path($request), ['state' => 'approved'], as: $this->owner);
        $this->call('POST', $this->path($request), ['state' => 'approved'], as: $this->second);

        $detail = $this->body($this->call('GET', $this->path($request, false), as: $this->viewer));
        self::assertSame(['Ada_L', 'Alan'], array_map(static fn (array $r): ?string => $r['author']['username'], $detail['reviews']));
        self::assertSame(['approved', 'approved'], array_column($detail['reviews'], 'state'));
        self::assertNull($detail['reviews'][0]['body']);
        self::assertSame(['approved' => 2, 'changes_requested' => 0], $detail['change_request']['reviews']);

        $listed = $this->body($this->call('GET', "/api/instances/{$this->instance}/change-requests", as: $this->editor));
        self::assertSame(['approved' => 2, 'changes_requested' => 0], $listed['change_requests'][0]['reviews']);
    }

    public function test_the_author_and_viewers_cannot_review_and_a_review_is_checked(): void
    {
        $request = $this->openRequest();

        $this->assertError($this->call('POST', $this->path($request), ['state' => 'approved'], as: $this->editor), 403, 'forbidden');
        $this->assertError($this->call('POST', $this->path($request), ['state' => 'approved'], as: $this->viewer), 403, 'forbidden');

        $other = $this->member('other@example.test', 'Other', true, 'solo');
        $this->assertError($this->call('POST', $this->path($request), ['state' => 'approved'], as: $other), 404, 'not_found');

        foreach ([['other' => 1], ['state' => 'lgtm'], ['state' => 1], ['state' => 'approved', 'body' => ''], ['state' => 'approved', 'body' => str_repeat('r', 5001)]] as $body) {
            $this->assertError($this->call('POST', $this->path($request), $body, as: $this->owner), 400, 'invalid_review');
        }

        $this->call('POST', $this->path($request, false) . '/close', as: $this->editor);
        $this->assertError($this->call('POST', $this->path($request), ['state' => 'approved'], as: $this->owner), 409, 'request_closed');
    }

    public function test_a_new_proposal_makes_reviews_stale_until_reviewed_again(): void
    {
        $request = $this->openRequest();
        $this->call('POST', $this->path($request), ['state' => 'approved'], as: $this->owner);
        $this->call('POST', $this->path($request), ['state' => 'changes_requested'], as: $this->second);

        $update = $this->uploadAndCommit($this->instance, $this->path($request, false) . '/uploads', [
            'base_version_id' => $this->base['id'],
            'files' => [$this->file('b.txt', 'y', 2)],
            ...self::game(),
        ], $this->editor);
        $this->assertSame(200, $update->getStatusCode(), (string) $update->getBody());
        self::assertSame(['approved' => 0, 'changes_requested' => 0], $this->body($update)['change_request']['reviews']);

        $detail = $this->body($this->call('GET', $this->path($request, false), as: $this->owner));
        self::assertSame([true, true], array_column($detail['reviews'], 'stale'));

        $again = $this->body($this->call('POST', $this->path($request), ['state' => 'approved'], as: $this->second))['review'];
        self::assertFalse($again['stale']);
        $detail = $this->body($this->call('GET', $this->path($request, false), as: $this->owner));
        self::assertSame(['approved' => 1, 'changes_requested' => 0], $detail['change_request']['reviews']);
    }

    public function test_a_reviewer_withdraws_only_their_own_review(): void
    {
        $request = $this->openRequest();
        $this->call('POST', $this->path($request), ['state' => 'approved'], as: $this->owner);
        $this->call('POST', $this->path($request), ['state' => 'approved'], as: $this->second);

        $this->assertSame(204, $this->call('DELETE', $this->path($request), as: $this->second)->getStatusCode());
        $this->assertSame(204, $this->call('DELETE', $this->path($request), as: $this->second)->getStatusCode());

        $detail = $this->body($this->call('GET', $this->path($request, false), as: $this->owner));
        self::assertSame(['Ada_L'], array_map(static fn (array $r): ?string => $r['author']['username'], $detail['reviews']));

        $missing = "/api/instances/{$this->instance}/change-requests/999999/reviews";
        $this->assertError($this->call('DELETE', $missing, as: $this->owner), 404, 'not_found');
    }

    /** @return array<string, mixed> A request the editor opened on the base version. */
    private function openRequest(): array
    {
        $response = $this->uploadAndCommit($this->instance, "/api/instances/{$this->instance}/change-requests", [
            'title' => 'Add b',
            'base_version_id' => $this->base['id'],
            'files' => [$this->file('mods/a.jar', 'a', 10), $this->file('b.txt', 'x', 1)],
            ...self::game(),
        ], $this->editor);
        $this->assertSame(201, $response->getStatusCode(), (string) $response->getBody());

        return $this->body($response)['change_request'];
    }

    /** @param array<string, mixed> $request */
    private function path(array $request, bool $reviews = true): string
    {
        $path = "/api/instances/{$this->instance}/change-requests/{$request['id']}";

        return $reviews ? "$path/reviews" : $path;
    }
}
