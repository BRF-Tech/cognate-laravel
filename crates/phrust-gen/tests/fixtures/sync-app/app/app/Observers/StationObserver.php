<?php

namespace App\Observers;

use App\Models\JournalEntry;
use App\Models\Station;

class StationObserver
{
    public function created(Station $station): void
    {
        JournalEntry::create(['topic' => 'station.created', 'subject' => $station->slug]);
    }

    public function updated(Station $station): void
    {
        JournalEntry::create(['topic' => 'station.updated', 'subject' => $station->slug.'@'.$station->elevation_m]);
    }

    public function saved(Station $station): void
    {
        JournalEntry::create(['topic' => 'station.saved', 'subject' => $station->label]);
    }
}
