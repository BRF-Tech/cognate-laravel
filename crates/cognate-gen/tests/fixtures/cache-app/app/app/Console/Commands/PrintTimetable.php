<?php

namespace App\Console\Commands;

use App\Models\Ferry;
use Illuminate\Console\Command;

/** Prints the running line's timetable as JSON, as the cache keeps it. */
class PrintTimetable extends Command
{
    protected $signature = 'ferry:timetable';

    protected $description = 'Print the timetable of the running ferry line.';

    public function handle(): int
    {
        $ferry = Ferry::where('active', true)->first();

        if (! $ferry) {
            $this->error('No line is running.');

            return self::FAILURE;
        }

        $timetable = $ferry->timetable();
        $text = (string) json_encode($timetable);
        $stops = count($timetable['stops']);
        $this->line($text);
        $this->info("Stops: {$stops}");

        return self::SUCCESS;
    }
}
