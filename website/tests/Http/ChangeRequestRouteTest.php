<?php

declare(strict_types=1);

namespace tests\Http;

use app\Storage\BlobStores;
use app\Sync\Quota;
use tests\Storage\FakeBlobStore;
use tests\Support\DatabaseTestCase;
use tests\Sync\SyncFixtures;

/** HTTP behaviour of /api/instances/{id}/change-requests: proposals, reads, comments, close, reopen and merge. */
final class ChangeRequestRouteTest extends DatabaseTestCase
{
    use SyncFixtures;
    use SyncCalls;

    private int $owner;
    private int $editor;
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
        $this->viewer = $this->member('linus@example.test', 'Linus', true, 'solo');
        $this->instance = $this->instance($this->owner);
        $this->share($this->instance, $this->editor, 'editor');
        $this->share($this->instance, $this->viewer, 'viewer');

        $this->base = $this->pushVersion($this->instance, $this->owner, [
            $this->file('mods/a.jar', 'a', 10),
            $this->file('config/b.toml', 'b', 20),
        ]);
    }

    protected function tearDown(): void
    {
        BlobStores::use(null);

        parent::tearDown();
    }

    public function test_an_editor_opens_a_request_from_a_proposal_upload(): void
    {
        $response = $this->propose($this->editor, 'Add shaders', [
            $this->file('mods/a.jar', 'a', 10),
            $this->file('config/b.toml', 'b2', 21),
            $this->file('shaderpacks/c.zip', 'c', 30),
        ], ['description' => "Adds a shader pack.\nTweaks the config."]);

        $this->assertSame(201, $response->getStatusCode(), (string) $response->getBody());
        $request = $this->body($response)['change_request'];
        self::assertSame('Add shaders', $request['title']);
        self::assertSame("Adds a shader pack.\nTweaks the config.", $request['description']);
        self::assertSame('open', $request['status']);
        self::assertSame(['username' => 'Grace'], $request['author']);
        self::assertSame($this->base['id'], $request['base_version_id']);
        self::assertSame('1.21.1', $request['minecraft_version']);
        self::assertSame(3, $request['file_count']);
        self::assertSame(61, $request['total_bytes']);
        self::assertNull($request['merged_version_id']);

        // The main line does not move.
        $latest = $this->body($this->call('GET', "/api/instances/{$this->instance}/versions/latest", as: $this->owner));
        self::assertSame($this->base['id'], $latest['version']['id']);
    }

    public function test_a_viewer_cannot_propose_and_a_proposal_is_checked(): void
    {
        $path = "/api/instances/{$this->instance}/change-requests";
        $files = [$this->file('a.txt', 'x', 1)];
        $body = ['title' => 'T', 'base_version_id' => $this->base['id'], 'files' => $files, ...self::game()];

        $this->assertError($this->call('POST', $path, $body, as: $this->viewer), 403, 'forbidden');

        $other = $this->member('other@example.test', 'Other', true, 'solo');
        $this->assertError($this->call('POST', $path, $body, as: $other), 404, 'not_found');

        $otherInstance = $this->instance($this->owner, 'Other');
        $otherVersion = $this->pushVersion($otherInstance, $this->owner, [$this->file('z.txt', 'z', 1)]);

        $bad = [
            'invalid_title' => [['title' => ''], ['title' => str_repeat('t', 121)], ['title' => "two\nlines"], ['title' => null]],
            'invalid_description' => [['description' => ''], ['description' => str_repeat('d', 10001)]],
            'invalid_base_version' => [['base_version_id' => $otherVersion['id']], ['base_version_id' => '1'], ['base_version_id' => 0]],
            'invalid_loader' => [['loader' => 'rift']],
        ];
        foreach ($bad as $code => $overrides) {
            foreach ($overrides as $override) {
                $this->assertError($this->call('POST', $path, [...$body, ...$override], as: $this->editor), 400, $code);
            }
        }

        $noBase = $body;
        unset($noBase['base_version_id']);
        $this->assertError($this->call('POST', $path, $noBase, as: $this->editor), 400, 'invalid_base_version');
        $this->assertError($this->call('POST', $path, [...$body, 'files' => []], as: $this->editor), 400, 'invalid_manifest');
    }

    public function test_only_the_author_updates_an_open_request_and_comments_stay(): void
    {
        $request = $this->body($this->propose($this->editor, 'First try', [$this->file('a.txt', 'x', 1)]))['change_request'];
        $comment = $this->call('POST', $this->path($request, 'comments'), ['body' => 'Looks good'], as: $this->owner);
        $this->assertSame(201, $comment->getStatusCode());

        $update = ['base_version_id' => $this->base['id'], 'files' => [$this->file('a.txt', 'y', 2), $this->file('b.txt', 'z', 3)], ...self::game()];

        $this->assertError($this->call('POST', $this->path($request, 'uploads'), $update, as: $this->owner), 403, 'forbidden');

        $updated = $this->uploadAndCommit($this->instance, $this->path($request, 'uploads'), [...$update, 'title' => 'Second try'], $this->editor);
        $this->assertSame(200, $updated->getStatusCode(), (string) $updated->getBody());
        $body = $this->body($updated)['change_request'];
        self::assertSame($request['id'], $body['id']);
        self::assertSame('Second try', $body['title']);
        self::assertSame(2, $body['file_count']);

        $shown = $this->body($this->call('GET', $this->path($request), as: $this->viewer));
        self::assertSame(['a.txt', 'b.txt'], array_column($shown['files'], 'path'));
        self::assertCount(1, $shown['comments']);
        self::assertSame('Looks good', $shown['comments'][0]['body']);

        $this->call('POST', $this->path($request, 'close'), as: $this->editor);
        $this->assertError($this->call('POST', $this->path($request, 'uploads'), $update, as: $this->editor), 409, 'request_closed');
    }

    public function test_the_detail_diffs_against_the_base_and_a_moved_head(): void
    {
        $request = $this->body($this->propose($this->editor, 'Change', [
            $this->file('mods/a.jar', 'a', 10),
            $this->file('config/b.toml', 'b2', 21),
            $this->file('shaderpacks/c.zip', 'c', 30),
        ]))['change_request'];

        $fresh = $this->body($this->call('GET', $this->path($request), as: $this->owner));
        self::assertFalse($fresh['stale']);
        self::assertNull($fresh['diff']['head']);
        self::assertSame(['shaderpacks/c.zip'], array_column($fresh['diff']['base']['added'], 'path'));
        self::assertSame(['config/b.toml'], array_column($fresh['diff']['base']['changed'], 'path'));
        self::assertSame([], $fresh['diff']['base']['removed']);
        self::assertIsString($fresh['files'][0]['url']);

        $this->pushVersion($this->instance, $this->owner, [$this->file('mods/a.jar', 'a', 10), $this->file('mods/d.jar', 'd', 5)]);

        $stale = $this->body($this->call('GET', $this->path($request), as: $this->owner));
        self::assertTrue($stale['stale']);
        self::assertSame(['config/b.toml', 'shaderpacks/c.zip'], array_column($stale['diff']['head']['added'], 'path'));
        self::assertSame(['mods/d.jar'], array_column($stale['diff']['head']['removed'], 'path'));
    }

    public function test_requests_list_by_status_for_every_role(): void
    {
        $first = $this->body($this->propose($this->editor, 'One', [$this->file('a.txt', 'x', 1)]))['change_request'];
        $second = $this->body($this->propose($this->editor, 'Two', [$this->file('b.txt', 'y', 1)]))['change_request'];
        $this->call('POST', $this->path($first, 'close'), as: $this->owner);

        $list = fn (string $query, int $as): array => array_column(
            $this->body($this->call('GET', "/api/instances/{$this->instance}/change-requests$query", as: $as))['change_requests'],
            'id',
        );

        self::assertSame([$second['id']], $list('', $this->viewer));
        self::assertSame([$first['id']], $list('?status=closed', $this->editor));
        self::assertSame([$second['id'], $first['id']], $list('?status=all', $this->owner));
        self::assertSame([], $list('?status=merged', $this->owner));
        $this->assertError($this->call('GET', "/api/instances/{$this->instance}/change-requests?status=draft", as: $this->owner), 400, 'invalid_status');
    }

    public function test_comments_need_a_role_and_a_valid_body(): void
    {
        $request = $this->body($this->propose($this->editor, 'One', [$this->file('a.txt', 'x', 1)]))['change_request'];

        $comment = $this->call('POST', $this->path($request, 'comments'), ['body' => "Line one\nLine two"], as: $this->viewer);
        $this->assertSame(201, $comment->getStatusCode());
        self::assertSame(['username' => 'Linus'], $this->body($comment)['comment']['author']);

        foreach ([['other' => 1], ['body' => ''], ['body' => str_repeat('c', 5001)], ['body' => 3]] as $body) {
            $this->assertError($this->call('POST', $this->path($request, 'comments'), $body, as: $this->editor), 400, 'invalid_comment');
        }

        $other = $this->member('other@example.test', 'Other', true, 'solo');
        $this->assertError($this->call('POST', $this->path($request, 'comments'), ['body' => 'hi'], as: $other), 404, 'not_found');
    }

    public function test_the_author_or_the_owner_closes_and_reopens(): void
    {
        $request = $this->body($this->propose($this->editor, 'One', [$this->file('a.txt', 'x', 1)]))['change_request'];

        $this->assertError($this->call('POST', $this->path($request, 'close'), as: $this->viewer), 403, 'forbidden');

        $closed = $this->body($this->call('POST', $this->path($request, 'close'), as: $this->editor))['change_request'];
        self::assertSame('closed', $closed['status']);
        self::assertIsString($closed['closed_at']);

        $again = $this->call('POST', $this->path($request, 'close'), as: $this->owner);
        $this->assertSame(200, $again->getStatusCode());

        $this->assertError($this->call('POST', $this->path($request, 'merge'), as: $this->owner), 409, 'request_closed');

        $reopened = $this->body($this->call('POST', $this->path($request, 'reopen'), as: $this->owner))['change_request'];
        self::assertSame('open', $reopened['status']);
        self::assertNull($reopened['closed_at']);
    }

    public function test_the_owner_merges_a_request_on_the_head_as_a_fast_forward(): void
    {
        $request = $this->body($this->propose($this->editor, 'Add shaders', [
            $this->file('mods/a.jar', 'a', 10),
            $this->file('shaderpacks/c.zip', 'c', 30),
        ]))['change_request'];

        $this->assertError($this->call('POST', $this->path($request, 'merge'), as: $this->editor), 403, 'forbidden');
        $this->assertError($this->call('POST', $this->path($request, 'merge'), as: $this->viewer), 403, 'forbidden');

        $merged = $this->call('POST', $this->path($request, 'merge'), as: $this->owner);
        $this->assertSame(201, $merged->getStatusCode(), (string) $merged->getBody());
        $body = $this->body($merged);

        $version = $body['version'];
        self::assertSame($this->base['id'], $version['parent_version_id']);
        self::assertSame($request['id'], $version['source_request_id']);
        self::assertSame('Add shaders', $version['message']);
        self::assertSame('Ada_L', $version['pushed_by']);
        self::assertSame('fabric', $version['loader']);
        self::assertSame(2, $version['file_count']);

        self::assertSame('merged', $body['change_request']['status']);
        self::assertSame($version['id'], $body['change_request']['merged_version_id']);
        self::assertIsString($body['change_request']['merged_at']);

        $latest = $this->body($this->call('GET', "/api/instances/{$this->instance}/versions/latest", as: $this->viewer));
        self::assertSame($version['id'], $latest['version']['id']);
        self::assertSame(['mods/a.jar', 'shaderpacks/c.zip'], array_column($latest['files'], 'path'));

        $this->assertError($this->call('POST', $this->path($request, 'merge'), as: $this->owner), 409, 'request_merged');
        $this->assertError($this->call('POST', $this->path($request, 'reopen'), as: $this->owner), 409, 'request_merged');
    }

    public function test_a_request_on_an_older_version_is_a_stale_base(): void
    {
        $request = $this->body($this->propose($this->editor, 'Late', [$this->file('a.txt', 'x', 1)]))['change_request'];
        $this->pushVersion($this->instance, $this->owner, [$this->file('mods/a.jar', 'a', 10)]);

        $this->assertError($this->call('POST', $this->path($request, 'merge'), as: $this->owner), 409, 'stale_base');
        self::assertSame('open', $this->body($this->call('GET', $this->path($request), as: $this->owner))['change_request']['status']);
    }

    public function test_an_open_requests_blobs_count_against_the_owner_until_it_closes(): void
    {
        self::assertSame(30, Quota::usedBytes($this->owner));

        $request = $this->body($this->propose($this->editor, 'Big', [$this->file('big.bin', 'big', 1000)]))['change_request'];
        self::assertSame(1030, Quota::usedBytes($this->owner));
        self::assertSame(0, Quota::usedBytes($this->editor));

        // The owner's next upload of the same bytes reuses them.
        $started = $this->body($this->call('POST', "/api/instances/{$this->instance}/uploads", [
            'files' => [$this->file('big.bin', 'big', 1000)],
            ...self::game(),
            'base_version_id' => $this->head($this->instance),
        ], as: $this->owner));
        self::assertSame(1, $started['reused']);
        self::assertSame([], $started['uploads']);

        $this->call('POST', $this->path($request, 'close'), as: $this->editor);
        self::assertSame(30, Quota::usedBytes($this->owner));
    }

    /**
     * Opens a request on the base version and returns the commit's response.
     *
     * @param list<array<string, mixed>> $files
     * @param array<string, mixed> $extra
     */
    private function propose(int $as, string $title, array $files, array $extra = []): \Psr\Http\Message\ResponseInterface
    {
        return $this->uploadAndCommit($this->instance, "/api/instances/{$this->instance}/change-requests", [
            'title' => $title,
            'base_version_id' => $this->base['id'],
            'files' => $files,
            ...self::game(),
            ...$extra,
        ], $as);
    }

    /** @param array<string, mixed> $request */
    private function path(array $request, ?string $action = null): string
    {
        $path = "/api/instances/{$this->instance}/change-requests/{$request['id']}";

        return $action === null ? $path : "$path/$action";
    }
}
