<?php

declare(strict_types=1);

namespace tests\Http;

use app\Mail\MemoryMailer;
use app\Storage\BlobStores;
use app\Sync\Lapses;
use tests\Storage\FakeBlobStore;
use tests\Support\DatabaseTestCase;
use tests\Sync\SyncFixtures;

/** A lapsed plan freezes an owner's instances, emails at day 60 and 83, and deletes the cloud copies at day 90. */
final class LapseTest extends DatabaseTestCase
{
    use SyncFixtures;
    use SyncCalls;

    private int $owner;
    private int $editor;
    private int $instance;

    protected function setUp(): void
    {
        parent::setUp();

        $this->blobs = new FakeBlobStore();
        BlobStores::use($this->blobs);
        MemoryMailer::reset();

        $this->owner = $this->member('ada@example.test', 'Ada_L', true, 'solo');
        $this->editor = $this->member('grace@example.test', 'Grace', true, 'solo');
        $this->instance = $this->instance($this->owner);
        $this->share($this->instance, $this->editor, 'editor');
        $this->pushVersion($this->instance, $this->owner, [$this->file('mods/a.jar', 'a', 10)]);
    }

    protected function tearDown(): void
    {
        BlobStores::use(null);

        parent::tearDown();
    }

    public function test_a_lapsed_owner_is_frozen_but_still_readable(): void
    {
        $this->lapse();

        self::assertTrue(Lapses::frozen($this->owner));
        $listed = $this->body($this->call('GET', '/api/instances', as: $this->editor))['instances'][0];
        self::assertTrue($listed['frozen']);
        self::assertNull($listed['deletes_at']);

        $proposal = ['title' => 'T', 'base_version_id' => $this->head($this->instance), 'files' => [$this->file('mods/b.jar', 'b', 1)], ...self::game()];
        $this->assertError($this->call('POST', "/api/instances/{$this->instance}/change-requests", $proposal, as: $this->editor), 409, 'instance_frozen');
        $this->assertError($this->call('POST', "/api/instances/{$this->instance}/uploads", ['base_version_id' => $this->head($this->instance), 'files' => [$this->file('mods/b.jar', 'b', 1)], ...self::game()], as: $this->owner), 403, 'plan_required');

        $latest = $this->call('GET', "/api/instances/{$this->instance}/versions/latest", as: $this->editor);
        $this->assertSame(200, $latest->getStatusCode());

        Lapses::track();
        $listed = $this->body($this->call('GET', '/api/instances', as: $this->owner))['instances'][0];
        self::assertIsString($listed['deletes_at']);
    }

    public function test_an_upload_begun_before_the_lapse_cannot_commit(): void
    {
        $started = $this->body($this->call('POST', "/api/instances/{$this->instance}/change-requests", [
            'title' => 'T',
            'base_version_id' => $this->head($this->instance),
            'files' => [$this->file('mods/b.jar', 'b', 1)],
            ...self::game(),
        ], as: $this->editor));
        foreach ($started['uploads'] as $upload) {
            $this->blobs->put($upload['sha256'], $upload['size']);
        }

        $this->lapse();
        $this->assertError(
            $this->call('POST', "/api/instances/{$this->instance}/uploads/{$started['upload_id']}/commit", as: $this->editor),
            409,
            'instance_frozen',
        );
    }

    public function test_tracking_starts_and_ends_lapses(): void
    {
        self::assertSame(['started' => 0, 'ended' => 0], Lapses::track());

        $this->lapse();
        self::assertSame(['started' => 1, 'ended' => 0], Lapses::track());
        self::assertSame(['started' => 0, 'ended' => 0], Lapses::track());

        $this->pdo()->prepare("UPDATE subscriptions SET status = 'active' WHERE user_id = ?")->execute([$this->owner]);
        self::assertSame(['started' => 0, 'ended' => 1], Lapses::track());
        self::assertFalse(Lapses::frozen($this->owner));
    }

    public function test_notices_go_at_day_60_and_83_once_each(): void
    {
        $this->lapse();
        Lapses::track();
        $mailer = new MemoryMailer();

        $this->lapsedDaysAgo(59);
        self::assertSame(0, Lapses::notify($mailer, 'https://lodestone.test'));

        $this->lapsedDaysAgo(60);
        self::assertSame(1, Lapses::notify($mailer, 'https://lodestone.test'));
        self::assertSame(0, Lapses::notify($mailer, 'https://lodestone.test'));

        $this->lapsedDaysAgo(83);
        self::assertSame(1, Lapses::notify($mailer, 'https://lodestone.test'));
        self::assertSame(0, Lapses::notify($mailer, 'https://lodestone.test'));

        $sent = MemoryMailer::sent();
        self::assertCount(2, $sent);
        self::assertSame('ada@example.test', $sent[0]['to']);
        self::assertStringContainsString('https://lodestone.test/dashboard/billing', $sent[0]['text']);
    }

    public function test_cloud_copies_are_deleted_after_90_days_unless_the_owner_paid_again(): void
    {
        $other = $this->member('linus@example.test', 'Linus', true, 'solo');
        $kept = $this->instance($other, 'Kept');
        $this->lapse();
        $this->pdo()->prepare("UPDATE subscriptions SET status = 'canceled' WHERE user_id = ?")->execute([$other]);
        Lapses::track();

        $this->lapsedDaysAgo(89);
        self::assertSame(0, Lapses::expire());

        $this->lapsedDaysAgo(90);
        // Linus pays again before the job runs.
        $this->pdo()->prepare("UPDATE subscriptions SET status = 'active' WHERE user_id = ?")->execute([$other]);
        self::assertSame(1, Lapses::expire());

        self::assertSame([$kept], array_map('intval', $this->pdo()->query('SELECT id FROM instances')->fetchAll(\PDO::FETCH_COLUMN)));
        self::assertSame(1, (int) $this->pdo()->query('SELECT COUNT(*) FROM owner_lapses')->fetchColumn());
    }

    private function lapse(): void
    {
        $this->pdo()->prepare("UPDATE subscriptions SET status = 'canceled' WHERE user_id = ?")->execute([$this->owner]);
    }

    private function lapsedDaysAgo(int $days): void
    {
        $this->pdo()->exec("UPDATE owner_lapses SET lapsed_at = DATE_SUB(NOW(6), INTERVAL $days DAY)");
    }
}
