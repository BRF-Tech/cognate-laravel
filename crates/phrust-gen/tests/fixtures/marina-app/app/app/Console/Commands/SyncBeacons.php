<?php

namespace App\Console\Commands;

use App\Models\Beacon;
use Illuminate\Console\Command;

/** Brings the harbour's beacons in line with the list it publishes. */
class SyncBeacons extends Command
{
    protected $signature = 'harbour:sync-beacons';

    protected $description = 'Bring the beacons in line with the published list.';

    /** key => [title, revision, colour] */
    private const BEACONS = [
        'north-mole' => ['North Mole Light', 'r4', 'green'],
        'south-mole' => ['South Mole Light', 'r2', 'red'],
        'outer-fairway' => ['Outer Fairway Buoy', 'r1', 'white'],
    ];

    public function handle(): int
    {
        foreach (self::BEACONS as $key => [$title, $revision, $colour]) {
            $beacon = Beacon::query()->firstOrNew(['key' => $key]);
            $beacon->title = $title;
            $beacon->revision = $revision;
            $beacon->signal = ['colour' => $colour, 'period' => 4];
            if (! $beacon->exists) {
                $beacon->lit = true;
            }
            $beacon->save();
        }

        $this->info('Beacons in line.');

        return self::SUCCESS;
    }
}
