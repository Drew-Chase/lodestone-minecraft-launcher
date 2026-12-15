<?php

declare(strict_types=1);

/**
 * The scheduled job: plan lapses, account purges, expired upload sessions and the blob sweep (app\Maintenance\Maintenance).
 * Run it hourly from cron with the PHP CLI, for example:
 *
 *     17 * * * * php /path/to/site/scripts/maintenance.php >> /path/to/site/api/var/maintenance.log 2>&1
 */

require_once __DIR__ . '/../vendor/autoload.php';

use app\Config\Config;
use app\Mail\MailerFactory;
use app\Maintenance\Maintenance;
use app\Storage\BlobStores;

if (PHP_SAPI !== 'cli') {
    exit(1);
}

try {
    Config::load(dirname(__DIR__) . '/api');

    $report = Maintenance::run(BlobStores::current(), MailerFactory::fromConfig(), rtrim(Config::need('APP_URL'), '/'));

    $line = gmdate('c');
    foreach ($report as $step => $count) {
        $line .= " $step=$count";
    }
    echo $line . "\n";
    exit(0);
} catch (\Throwable $error) {
    fwrite(STDERR, gmdate('c') . ' maintenance failed: ' . $error::class . ': ' . $error->getMessage() . "\n");
    exit(1);
}
