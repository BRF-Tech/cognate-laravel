<?php

namespace App\Console\Commands;

use App\Models\Hull;
use App\Models\Quay;
use App\Models\Warden;
use Illuminate\Console\Command;

/** Opens the harbour for a season: its warden, its quay's moorings, the hulls' papers. */
class OpenHarbour extends Command
{
    protected $signature = 'harbour:open
                            {--season=spring : The season the moorings are let for}
                            {--deck=deck@quay.test : The address of the deck hand}';

    protected $description = 'Open the harbour for a season (runs again without harm).';

    /** code => [depth, label] */
    private const MOORINGS = [
        'A1' => [12, 'Visitor berth'],
        'A2' => [9, 'Day berth'],
    ];

    public function handle(): int
    {
        $season = (string) $this->option('season');
        $deck = (string) $this->option('deck');

        Warden::query()->updateOrCreate(
            ['email' => 'warden@quay.test'],
            ['name' => 'Night Warden', 'password' => 'slack-water'],
        );

        Warden::query()->firstOrCreate(
            ['email' => $deck],
            ['name' => 'Deck Hand', 'password' => 'slack-water'],
        );

        $quay = Quay::query()->firstOrCreate(['name' => 'West Quay'], ['code' => 'W']);

        foreach (self::MOORINGS as $code => [$depth, $label]) {
            $quay->moorings()->updateOrCreate(['code' => $code], [
                'label' => $label.' for '.$season,
                'depth_m' => $depth,
                'gear' => ['cleats' => 2, 'season' => $season],
                'active' => true,
            ]);
        }

        foreach (['Curlew', 'Dunlin'] as $name) {
            $hull = Hull::query()->where('name', $name)->first();
            if ($hull !== null) {
                $hull->update(['specs' => ['keel' => 'fin'] + ($hull->specs ?? [])]);
            }
        }

        $boat = Hull::query()->where('name', 'Dunlin')->firstOrFail();
        $boat->rig = 'ketch';
        $boat->save();

        $this->info('Harbour open for '.$season.'.');

        return self::SUCCESS;
    }
}
