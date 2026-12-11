<?php

namespace App\Console\Commands;

use App\Models\Trashlet;
use Illuminate\Console\Command;

/** Counts the rows of a model with own SoftDeletes: PHP's count() skips trashed rows. */
class CountTrashlets extends Command
{
    protected $signature = 'trashlets:count';

    protected $description = 'Count the trashlets that are not deleted.';

    public function handle(): int
    {
        $this->line('Live: '.Trashlet::query()->count());

        return self::SUCCESS;
    }
}
