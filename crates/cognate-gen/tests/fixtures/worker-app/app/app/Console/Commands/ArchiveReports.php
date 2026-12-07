<?php

namespace App\Console\Commands;

use Illuminate\Console\Command;
use Illuminate\Support\Facades\File;

/** Copies finished report exports into the archive: the monthly bundles, then the loose CSVs. */
class ArchiveReports extends Command
{
    protected $signature = 'reports:archive';

    protected $description = 'Copy the exported reports into storage/archive.';

    public function handle(): int
    {
        $exports = storage_path('exports');
        $archive = storage_path('archive');

        if (! File::isDirectory($exports)) {
            $this->warn("Nothing to archive: {$exports} is missing.");

            return self::FAILURE;
        }

        $bundleRoot = $exports.'/monthly';
        if (File::isDirectory($bundleRoot)) {
            foreach (File::directories($bundleRoot) as $monthPath) {
                $month = basename($monthPath);
                foreach (File::allFiles($monthPath) as $part) {
                    if ($part->getExtension() === 'tmp') {
                        continue;
                    }
                    $copyTo = $archive.'/'.$month.'/'.$part->getRelativePathname();
                    File::ensureDirectoryExists(dirname($copyTo));
                    File::copy($part->getPathname(), $copyTo);
                }
            }
        }

        File::ensureDirectoryExists($archive.'/loose');
        $looseCount = 0;
        foreach (File::glob($exports.'/report-*.csv') as $csvPath) {
            File::copy($csvPath, $archive.'/loose/'.basename($csvPath));
            $looseCount++;
        }
        $this->comment("{$looseCount} loose CSV file(s) archived under {$archive}");

        $this->callSilently('orders:summarize', ['--limit' => 3]);

        return self::SUCCESS;
    }
}
