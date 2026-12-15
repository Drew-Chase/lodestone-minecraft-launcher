<?php

declare(strict_types=1);

namespace tests\Sync;

use app\Mail\MemoryMailer;
use app\Maintenance\Maintenance;
use tests\Storage\FakeBlobStore;
use tests\Support\DatabaseTestCase;

/** The scheduled job runs every step and reports what each did. */
final class MaintenanceTest extends DatabaseTestCase
{
    use SyncFixtures;

    public function test_a_run_reports_every_step_and_a_second_run_has_nothing_to_do(): void
    {
        $owner = $this->member('ada@example.test', 'Ada_L');
        $instance = $this->instance($owner);
        $this->insertVersion($instance, $owner, [['path' => 'mods/a.jar', 'sha256' => $this->digest('a'), 'size' => 1]]);
        $this->blob($this->digest('orphan'), 1);

        $store = new FakeBlobStore();
        $first = Maintenance::run($store, new MemoryMailer(), 'https://lodestone.test');
        self::assertSame(1, $first['lapses_started']);
        self::assertSame(1, $first['blobs_deleted']);
        self::assertSame([
            'lapses_started', 'lapses_ended', 'lapse_notices', 'lapsed_instances_deleted', 'accounts_purged',
            'upload_sessions_removed', 'unclaimed_objects_deleted', 'blobs_deleted',
        ], array_keys($first));

        $second = Maintenance::run($store, new MemoryMailer(), 'https://lodestone.test');
        self::assertSame([0], array_values(array_unique($second)));
    }
}
