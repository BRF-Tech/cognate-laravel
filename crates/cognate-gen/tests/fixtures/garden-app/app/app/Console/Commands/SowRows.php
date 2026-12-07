<?php

namespace App\Console\Commands;

use App\Garden\Soil;
use App\Models\Bed;
use Illuminate\Console\Command;

class SowRows extends Command
{
    protected $signature = 'garden:sow
                            {--rows=4 : How many beds to sow}
                            {--dice=7 : The seed the planting dice start from}
                            {--soil=clay : What the beds are dug into}';

    protected $description = 'Sows the beds from the seed tin.';

    private array $tin = ['kale', 'leek', 'chard', 'pea', 'bean', 'beet', 'onion'];

    private array $beds = [
        ['name' => 'north', 'soil' => 'clay'],
        ['name' => 'east', 'soil' => 'sand'],
        ['name' => 'pond', 'soil' => 'wet'],
        ['name' => 'south', 'soil' => 'loam'],
        ['name' => 'west', 'soil' => 'clay'],
        ['name' => 'shed', 'soil' => 'stone'],
    ];

    public function handle(): int
    {
        mt_srand((int) $this->option('dice'));
        $plan = $this->sow((int) $this->option('rows'), 0.6);

        foreach ($plan as $bed => $crop) {
            $this->line($bed.': '.$crop);
        }

        $tally = new Bed([
            'label' => 'sown '.count($plan),
            'sown_on' => 'today',
            'ripe_on' => 'later',
            'overdue' => count($plan) > 2,
        ]);
        $tally->save();

        $this->info(count($plan).' beds sown, tally '.$tally->id);

        $soil = Soil::from((string) $this->option('soil'));
        $wet = $soil->holdsWater();
        switch ($soil) {
            case Soil::Clay:
                $this->line('heavy soil');
                break;
            case Soil::Sand:
            case Soil::Loam:
                $this->line('light soil');
                break;
        }
        $this->line($wet ? 'keeps water' : 'drains');

        return self::SUCCESS;
    }

    /**
     * @return array<string, string>
     */
    private function sow(int $rows, float $care): array
    {
        $plan = [];
        $seen = 0;

        foreach ($this->beds as $bed) {
            if ($rows > 0 && ++$seen > $rows) {
                break;
            }

            $soil = $bed['soil'];
            switch ($soil) {
                case 'clay':
                case 'loam':
                    $yield = $care * 1.5;
                    break;
                case 'stone':
                    continue 2;
                default:
                    $yield = $care / 2;
            }

            $crop = $this->tin[array_rand($this->tin)];
            if ($crop === 'onion') {
                continue;
            }

            $plan[$bed['name']] = $crop.' x'.(int) round(max(1, min(9, $yield * 4 + mt_rand(0, 3))));
        }

        return $plan;
    }
}
