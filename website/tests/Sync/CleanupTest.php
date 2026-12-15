<?php

declare(strict_types=1);

namespace tests\Sync;

use app\Auth\AuthException;
use app\Storage\BlobKeys;
use app\Sync\Cleanup;
use tests\Storage\FakeBlobStore;
use tests\Support\DatabaseTestCase;

/** Version deletion, the blob sweep and the removal of old upload sessions. */
final class CleanupTest extends DatabaseTestCase
{
    use SyncFixtures;

    private FakeBlobStore $store;
    private int $owner;
    private int $instance;

    protected function setUp(): void
    {
        parent::setUp();

        $this->store = new FakeBlobStore();
        $this->owner = $this->member('ada@example.test', 'Ada_L', true, 'solo');
        $this->instance = $this->instance($this->owner);
    }

    public function test_an_old_version_is_deleted_but_never_the_head(): void
    {
        $old = $this->insertVersion($this->instance, $this->owner, [$this->entry('a')]);
        $head = $this->insertVersion($this->instance, $this->owner, [$this->entry('b')]);

        $this->assertThrowsCode('version_is_head', fn () => Cleanup::deleteVersion($this->instance, $head));
        $this->assertThrowsCode('not_found', fn () => Cleanup::deleteVersion($this->instance($this->owner, 'Other'), $old));

        Cleanup::deleteVersion($this->instance, $old);
        self::assertSame(0, (int) $this->pdo()->query("SELECT COUNT(*) FROM instance_versions WHERE id = $old")->fetchColumn());
        self::assertSame(0, (int) $this->pdo()->query("SELECT COUNT(*) FROM version_files WHERE version_id = $old")->fetchColumn());
        $this->assertThrowsCode('not_found', fn () => Cleanup::deleteVersion($this->instance, $old));
    }

    public function test_the_sweep_deletes_only_blobs_nothing_refers_to(): void
    {
        $old = $this->insertVersion($this->instance, $this->owner, [$this->entry('gone'), $this->entry('kept')]);
        $this->insertVersion($this->instance, $this->owner, [$this->entry('kept')]);
        $this->stored('gone', 'kept', 'requested', 'uploading');

        // A closed request may be reopened, so its files stay.
        $this->pdo()->exec(
            "INSERT INTO change_requests (instance_id, author_id, title, status, minecraft_version, loader, file_count, total_bytes)
             VALUES ({$this->instance}, {$this->owner}, 'T', 'closed', '1.21.1', 'fabric', 1, 1)"
        );
        $request = (int) $this->pdo()->lastInsertId();
        $this->blob($this->digest('requested'), 1);
        $this->pdo()->prepare("INSERT INTO change_request_files (request_id, path, sha256, size, mtime_ms) VALUES (?, 'mods/r.jar', ?, 1, 1)")
            ->execute([$request, $this->digest('requested')]);

        // An upload that may still commit lists this blob.
        $this->blob($this->digest('uploading'), 1);
        $this->session('s1', 'open', [$this->digest('uploading')], '+1 HOUR');

        Cleanup::deleteVersion($this->instance, $old);
        self::assertSame(1, Cleanup::sweepBlobs($this->store));

        self::assertFalse($this->store->has(BlobKeys::forSha256($this->digest('gone'))));
        foreach (['kept', 'requested', 'uploading'] as $seed) {
            self::assertTrue($this->store->has(BlobKeys::forSha256($this->digest($seed))), $seed);
        }
        self::assertSame(3, (int) $this->pdo()->query('SELECT COUNT(*) FROM blobs')->fetchColumn());
        self::assertSame(0, Cleanup::sweepBlobs($this->store));
    }

    public function test_old_sessions_go_and_take_the_objects_only_they_wrote(): void
    {
        $this->insertVersion($this->instance, $this->owner, [$this->entry('listed')]);
        $mine = $this->digest('mine');
        $theirs = $this->digest('theirs');
        $listed = $this->digest('listed');
        $this->store->markStored($mine, 1, tag: 'old');
        $this->store->markStored($theirs, 1, tag: 'newer');
        $this->store->markStored($listed, 1, tag: 'old');

        $this->session('old', 'open', [$mine, $theirs, $listed], '-2 DAY');
        $this->session('done', 'committed', [$listed], '-2 DAY');
        $this->session('recent', 'open', [$mine], '-1 HOUR');

        self::assertSame(['sessions' => 2, 'objects' => 1], Cleanup::expireSessions($this->store));
        self::assertFalse($this->store->has(BlobKeys::forSha256($mine)));
        self::assertTrue($this->store->has(BlobKeys::forSha256($theirs)));
        self::assertTrue($this->store->has(BlobKeys::forSha256($listed)));
        self::assertSame(['recent'], $this->pdo()->query('SELECT id FROM upload_sessions')->fetchAll(\PDO::FETCH_COLUMN));
    }

    /** @return array{path: string, sha256: string, size: int} */
    private function entry(string $seed): array
    {
        return ['path' => "mods/$seed.jar", 'sha256' => $this->digest($seed), 'size' => 1];
    }

    private function stored(string ...$seeds): void
    {
        foreach ($seeds as $seed) {
            $this->store->markStored($this->digest($seed), 1);
        }
    }

    /** @param list<string> $hashes */
    private function session(string $id, string $status, array $hashes, string $expires): void
    {
        $files = array_map(static fn (string $sha256): array => ['path' => "mods/$sha256.jar", 'sha256' => $sha256, 'size' => 1, 'mtime_ms' => 1], $hashes);
        [$sign, $amount, $unit] = sscanf($expires, '%[+-]%d %s');
        $function = $sign === '+' ? 'DATE_ADD' : 'DATE_SUB';
        $this->pdo()->prepare(
            "INSERT INTO upload_sessions (id, instance_id, user_id, manifest, file_count, total_bytes, status, purpose, details, expires_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, 'version', '{}', $function(NOW(6), INTERVAL $amount $unit))"
        )->execute([$id, $this->instance, $this->owner, json_encode($files), count($files), count($files), $status]);
    }

    private function assertThrowsCode(string $code, callable $work): void
    {
        try {
            $work();
            self::fail("Expected $code");
        } catch (AuthException $error) {
            self::assertSame($code, $error->getMessage());
        }
    }
}
