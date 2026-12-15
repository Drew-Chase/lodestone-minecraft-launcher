<?php

declare(strict_types=1);

namespace app\Maintenance;

use app\Mail\Mailer;
use app\Storage\BlobStore;
use app\Sync\Cleanup;
use app\Sync\Lapses;
use app\Users\AccountDeletion;

/**
 * The scheduled work, run by scripts/maintenance.php from cron (hourly is enough). Each step is safe to run again, and a
 * step that stops part-way finishes on the next run. Order matters: lapses and purges delete rows before the blob sweep
 * looks for blobs nothing refers to.
 */
final class Maintenance
{
    private function __construct()
    {
    }

    /**
     * @return array<string, int> What each step did, for the log.
     */
    public static function run(BlobStore $store, Mailer $mailer, string $appUrl): array
    {
        $tracked = Lapses::track();
        $report = [
            'lapses_started' => $tracked['started'],
            'lapses_ended' => $tracked['ended'],
            'lapse_notices' => Lapses::notify($mailer, $appUrl),
            'lapsed_instances_deleted' => Lapses::expire(),
            'accounts_purged' => AccountDeletion::purge(),
        ];

        $sessions = Cleanup::expireSessions($store);
        $report['upload_sessions_removed'] = $sessions['sessions'];
        $report['unclaimed_objects_deleted'] = $sessions['objects'];
        $report['blobs_deleted'] = Cleanup::sweepBlobs($store);

        return $report;
    }
}
