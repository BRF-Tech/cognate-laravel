<?php

namespace App\Console\Commands;

use App\Models\Ferry;
use Illuminate\Console\Command;

/** Forgets the running line's cached timetable, then reads it twice: once fresh, once kept. */
class RefreshTimetable extends Command
{
    protected $signature = 'ferry:refresh';

    protected $description = 'Read the running ferry line\'s timetable again from its crossings.';

    public function handle(): int
    {
        $ferry = Ferry::where('active', true)->first();

        if (! $ferry) {
            $this->error('No line is running.');

            return self::FAILURE;
        }

        $ferry->forgetTimetable();
        $this->info('Forgotten.');

        $first = $ferry->timetable();
        $again = $ferry->timetable();
        $before = count($first['stops']);
        $after = count($again['stops']);
        $this->line("Stops: {$before} then {$after}");

        return self::SUCCESS;
    }
}
