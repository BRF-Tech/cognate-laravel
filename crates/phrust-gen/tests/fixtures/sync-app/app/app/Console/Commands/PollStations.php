<?php

namespace App\Console\Commands;

use App\Jobs\PollStation;
use Illuminate\Console\Command;

class PollStations extends Command
{
    protected $signature = 'greenhouse:poll {slug : The station to read}';

    protected $description = 'Queue a reading of one weather station.';

    public function handle(): int
    {
        PollStation::dispatch($this->argument('slug'));
        $this->line('queued a reading of '.$this->argument('slug'));

        return self::SUCCESS;
    }
}
