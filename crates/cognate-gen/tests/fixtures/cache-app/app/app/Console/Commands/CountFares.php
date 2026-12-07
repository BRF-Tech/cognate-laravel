<?php

namespace App\Console\Commands;

use App\Models\Ferry;
use Illuminate\Console\Command;

/** Prints how many fares the running line sells, from the cache when it has the count. */
class CountFares extends Command
{
    protected $signature = 'ferry:fares';

    protected $description = 'Count the fares of the running ferry line.';

    public function handle(): int
    {
        $ferry = Ferry::where('active', true)->first();

        if (! $ferry) {
            $this->error('No line is running.');

            return self::FAILURE;
        }

        $this->line('Fares: '.$ferry->fareCount());

        return self::SUCCESS;
    }
}
