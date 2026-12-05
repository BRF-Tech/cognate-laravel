<?php

namespace App\Console\Commands;

use App\Models\Ferry;
use Illuminate\Console\Command;

/** Prints when the running line was set up (cached with a date in it: not a plain value). */
class LineSince extends Command
{
    protected $signature = 'ferry:since';

    protected $description = 'Print when the running ferry line was set up.';

    public function handle(): int
    {
        $ferry = Ferry::where('active', true)->first();

        if (! $ferry) {
            $this->error('No line is running.');

            return self::FAILURE;
        }

        $since = $ferry->since();
        $this->line('Since: '.count($since));

        return self::SUCCESS;
    }
}
