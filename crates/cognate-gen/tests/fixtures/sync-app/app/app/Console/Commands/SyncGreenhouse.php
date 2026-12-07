<?php

namespace App\Console\Commands;

use App\Models\Bed;
use App\Models\Seedling;
use App\Models\Station;
use Illuminate\Console\Command;

/**
 * Brings the greenhouse in line with the planting plan. Running it twice changes nothing but
 * the journal's `saved` lines; a new height updates the fern and moves the roof station.
 */
class SyncGreenhouse extends Command
{
    protected $signature = 'greenhouse:sync {--height=40 : How tall the fern is now, in millimetres}';

    protected $description = 'Bring the beds, seedlings and stations in line with the planting plan.';

    public function handle(): int
    {
        $this->line('beds before: '.Bed::count());

        $north = Bed::updateOrCreate(['code' => 'N-1'], ['zone' => 'north', 'capacity' => 12, 'heated' => true]);
        $this->line("north bed {$north->code} holds {$north->capacity}");

        $height = (int) $this->option('height');
        $fern = Seedling::query()->updateOrCreate(
            ['tag' => 'FERN-01'],
            ['bed_id' => $north->id, 'species' => 'fern', 'height_mm' => $height],
        );
        $this->line('fern is '.$fern->height_mm.' mm');

        $moss = $north->seedlings()->updateOrCreate(
            ['tag' => 'MOSS-02'],
            ['species' => 'moss', 'height_mm' => 5, 'traits' => ['shade' => true, 'water' => 'daily']],
        );
        $this->line($moss->wasRecentlyCreated ? 'moss planted' : 'moss already there');

        $basil = Seedling::firstOrCreate(['tag' => 'BASIL-03'], ['bed_id' => $north->id, 'species' => 'basil', 'height_mm' => 12]);
        $this->line(($basil->wasRecentlyCreated ? 'planted ' : 'kept ').$basil->tag);

        $north->seedlings()->firstOrCreate(['tag' => 'MINT-04'], ['species' => 'mint', 'height_mm' => 9]);

        $roof = Station::query()->firstOrNew(['slug' => 'roof'], ['label' => 'Roof mast']);
        $roof->elevation_m = $height > 50 ? 16 : 14;
        $roof->settings = ['interval' => 60, 'units' => ['temp' => 'C', 'wind' => 'kmh']];
        if (! $roof->exists) {
            $roof->calibrated = false;
        }
        $roof->save();
        $this->line('roof station: '.$roof->label.', '.($roof->calibrated ? 'calibrated' : 'needs calibration'));

        $south = Bed::where('zone', 'south')->first();
        $top = $south?->tallestSeedling();
        $this->line('south tallest: '.($top?->tag ?? 'nothing'));
        $best = $north->tallestSeedling();
        $this->line('north tallest: '.($best?->tag ?? 'nothing'));

        $this->info('seedlings in the north bed: '.Seedling::query()->where('bed_id', $north->id)->count());

        return self::SUCCESS;
    }
}
