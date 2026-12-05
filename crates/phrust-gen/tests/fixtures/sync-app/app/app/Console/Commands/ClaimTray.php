<?php

namespace App\Console\Commands;

use App\Models\Tray;
use Illuminate\Console\Command;
use Illuminate\Support\Facades\DB;

/** Hands the first idle tray to a gardener; trays other workers hold are skipped, not waited for. */
class ClaimTray extends Command
{
    protected $signature = 'greenhouse:claim {gardener : Who takes the tray}';

    protected $description = 'Hand the first idle seed tray to a gardener.';

    public function handle(): int
    {
        $gardener = $this->argument('gardener');
        $label = DB::transaction(function () use ($gardener): ?string {
            $tray = Tray::query()->where('state', 'idle')->oldest('id')->lock('FOR UPDATE SKIP LOCKED')->first();
            if ($tray === null) {
                return null;
            }
            $tray->update(['state' => 'busy', 'holder' => $gardener]);

            return $tray->label;
        });

        if ($label === null) {
            $this->warn('every tray is taken');

            return self::FAILURE;
        }

        $this->info($gardener.' took '.$label);
        $this->line('trays still idle: '.Tray::query()->where('state', 'idle')->count());

        return self::SUCCESS;
    }
}
