<?php

namespace App\Console\Commands;

use App\Models\Harvest;
use Illuminate\Console\Command;

class LogHarvest extends Command
{
    protected $signature = 'garden:log
                            {--day=2026-06-01 : The day it was picked}
                            {--grams=250 : What it weighed}';

    protected $description = 'Logs a harvest and reads the latest one back.';

    public function handle(): int
    {
        Harvest::create([
            'picked_on' => (string) $this->option('day'),
            'grams' => (int) $this->option('grams'),
        ]);

        $latest = Harvest::query()->orderByDesc('id')->first();
        $this->line($latest->summary());

        return self::SUCCESS;
    }
}
