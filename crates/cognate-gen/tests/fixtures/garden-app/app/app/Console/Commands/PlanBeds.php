<?php

namespace App\Console\Commands;

use App\Garden\Season;
use App\Models\Bed;
use Illuminate\Console\Command;
use Illuminate\Support\Carbon;

class PlanBeds extends Command
{
    protected $signature = 'garden:plan
                            {--beds=4 : How many beds to lay out}
                            {--fallow=2 : The bed that rests this year}';

    protected $description = 'Lays the garden beds out back from today.';

    public function handle(): int
    {
        $today = Carbon::now();
        $beds = (int) $this->option('beds');
        $fallow = (int) $this->option('fallow');
        $laid = 0;

        for ($n = 1; $n <= $beds; $n++) {
            if ($n === $fallow) {
                $this->line('bed '.$n.' rests');

                continue;
            }

            $sown = $today->copy()->subMonths($n * 4 + 1)->subDays($n * 2);
            $ripe = $sown->copy()->addMonths(3)->addDays($n);
            $months = $sown->diffInMonths($today);
            $days = $ripe->diffInDays($sown);
            $vigour = max(0.25, min(4.5, ($months - 2) / 3 + ($n / 8)));

            Bed::create([
                'label' => 'B'.$n,
                'sown_on' => $sown->toDateString(),
                'ripe_on' => $ripe->toDateString(),
                'overdue' => $ripe->lt($today),
            ]);
            $this->line("bed {$n}: {$months} months, {$days} days, vigour {$vigour}, ".Season::of($n + 2));
            $laid++;
        }

        $left = $laid;
        while ($left > 0) {
            $left--;

            if ($left === 1) {
                break;
            }
        }

        foreach (Bed::query()->orderBy('id')->get() as $bed) {
            if (! $bed->overdue) {
                continue;
            }

            $this->line('harvest '.$bed->label);
        }

        $this->info("laid {$laid}, left {$left}");

        return self::SUCCESS;
    }
}
