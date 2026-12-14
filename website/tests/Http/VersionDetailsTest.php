<?php

declare(strict_types=1);

namespace tests\Http;

use app\Storage\BlobStores;
use tests\Storage\FakeBlobStore;
use tests\Support\DatabaseTestCase;
use tests\Sync\SyncFixtures;

/** Each version records its game, its parent, an optional message and its source request. */
final class VersionDetailsTest extends DatabaseTestCase
{
    use SyncFixtures;
    use SyncCalls;

    protected function setUp(): void
    {
        parent::setUp();

        $this->blobs = new FakeBlobStore();
        BlobStores::use($this->blobs);
    }

    protected function tearDown(): void
    {
        BlobStores::use(null);

        parent::tearDown();
    }

    public function test_a_pushed_version_records_its_game_message_and_parent(): void
    {
        $owner = $this->member('ada@example.test', 'Ada_L', true, 'solo');
        $instance = $this->instance($owner);

        $first = $this->pushVersion($instance, $owner, [$this->file('a.txt', 'a', 5)], ['message' => "First\nversion"]);
        self::assertSame('1.21.1', $first['minecraft_version']);
        self::assertSame('fabric', $first['loader']);
        self::assertSame('0.16.5', $first['loader_version']);
        self::assertNull($first['parent_version_id']);
        self::assertSame("First\nversion", $first['message']);
        self::assertNull($first['source_request_id']);
        self::assertSame('Ada_L', $first['pushed_by']);

        $second = $this->pushVersion($instance, $owner, [$this->file('b.txt', 'b', 5)], [
            'minecraft_version' => '1.21.4',
            'loader' => 'vanilla',
            'loader_version' => null,
        ]);
        self::assertSame($first['id'], $second['parent_version_id']);
        self::assertSame('vanilla', $second['loader']);
        self::assertNull($second['loader_version']);
        self::assertNull($second['message']);

        $listed = $this->body($this->call('GET', "/api/instances/$instance/versions", as: $owner))['versions'];
        self::assertSame([$second, $first], $listed);

        $latest = $this->body($this->call('GET', "/api/instances/$instance/versions/latest", as: $owner));
        self::assertSame($second, $latest['version']);

        $instanceBody = $this->body($this->call('GET', "/api/instances/$instance", as: $owner))['instance'];
        self::assertSame($second, $instanceBody['latest_version']);
    }

    public function test_a_version_written_before_the_game_fields_returns_them_as_null(): void
    {
        $owner = $this->member('ada@example.test', 'Ada_L', true, 'solo');
        $instance = $this->instance($owner);
        $this->insertVersion($instance, $owner, [['path' => 'a.txt', 'sha256' => $this->digest('a'), 'size' => 1]]);

        $version = $this->body($this->call('GET', "/api/instances/$instance/versions/latest", as: $owner))['version'];

        foreach (['minecraft_version', 'loader', 'loader_version', 'parent_version_id', 'message', 'source_request_id'] as $key) {
            self::assertArrayHasKey($key, $version);
            self::assertNull($version[$key]);
        }
    }

    public function test_an_upload_needs_valid_game_fields_and_message(): void
    {
        $owner = $this->member('ada@example.test', 'Ada_L', true, 'solo');
        $instance = $this->instance($owner);
        $files = [$this->file('a.txt', 'a', 1)];

        $cases = [
            'invalid_minecraft_version' => [
                ['minecraft_version' => null],
                ['minecraft_version' => ''],
                ['minecraft_version' => '1.21 1'],
                ['minecraft_version' => str_repeat('1', 33)],
                ['minecraft_version' => 121],
            ],
            'invalid_loader' => [['loader' => null], ['loader' => 'liteloader'], ['loader' => 'Fabric']],
            'invalid_loader_version' => [
                ['loader_version' => null],
                ['loader_version' => ''],
                ['loader' => 'vanilla', 'loader_version' => '1.0'],
            ],
            'invalid_message' => [
                ['message' => ''],
                ['message' => '   '],
                ['message' => str_repeat('a', 501)],
                ['message' => "bell\x07"],
                ['message' => 7],
            ],
        ];

        foreach ($cases as $code => $bodies) {
            foreach ($bodies as $override) {
                $body = ['files' => $files, ...self::game(), ...$override];
                $this->assertError($this->call('POST', "/api/instances/$instance/uploads", $body, as: $owner), 400, $code);
            }
        }

        $accepted = ['minecraft_version' => '24w14a', 'loader' => 'neoforge', 'loader_version' => '21.1.77-beta', 'message' => str_repeat('é', 500)];
        $body = ['files' => $files, ...$accepted, 'base_version_id' => $this->head($instance)];
        $this->assertSame(201, $this->call('POST', "/api/instances/$instance/uploads", $body, as: $owner)->getStatusCode());

        $missing = ['files' => $files, 'loader' => 'fabric', 'loader_version' => '0.16.5'];
        $this->assertError($this->call('POST', "/api/instances/$instance/uploads", $missing, as: $owner), 400, 'invalid_minecraft_version');
    }

    public function test_deleting_an_instance_with_a_version_chain_and_requests_removes_them(): void
    {
        $owner = $this->member('ada@example.test', 'Ada_L', true, 'solo');
        $instance = $this->instance($owner);
        $first = $this->pushVersion($instance, $owner, [$this->file('a.txt', 'a', 1)]);
        $this->pushVersion($instance, $owner, [$this->file('b.txt', 'b', 1)]);
        $this->uploadAndCommit($instance, "/api/instances/$instance/change-requests", [
            'title' => 'Proposal',
            'base_version_id' => $first['id'],
            'files' => [$this->file('c.txt', 'c', 1)],
            ...self::game(),
        ], $owner);

        $this->assertSame(204, $this->call('DELETE', "/api/instances/$instance", as: $owner)->getStatusCode());

        foreach (['instance_versions', 'version_files', 'change_requests', 'change_request_files'] as $table) {
            self::assertSame(0, (int) $this->pdo()->query("SELECT COUNT(*) FROM $table")->fetchColumn(), $table);
        }
    }
}
