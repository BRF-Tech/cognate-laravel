<?php

namespace App\Console\Commands;

use App\Formats\FormatShelf;
use App\Models\Branch;
use App\Models\BranchFormat;
use App\Models\Format;
use Illuminate\Console\Command;

/** Brings the catalog's formats in line with the ones the enabled modules register. */
class SyncFormats extends Command
{
    protected $signature = 'catalog:sync-formats';

    protected $description = 'Bring the catalog formats in line with the modules.';

    public function handle(FormatShelf $shelf): int
    {
        $formats = $shelf->all();

        foreach ($formats as $key => $format) {
            $row = Format::query()->firstOrNew(['key' => $key]);
            $row->label = $format->label();
            $row->revision = $format->revision();
            $row->meta = ['reader' => $format->reader()];
            if (! $row->exists) {
                $row->active = true;
            }
            $row->save();
        }

        Branch::query()->cursor()->each(
            fn (Branch $branch) => BranchFormat::assignAll($branch->getKey())
        );

        $this->info(count($formats).' formats: '.implode(', ', array_keys($formats)));

        return self::SUCCESS;
    }
}
