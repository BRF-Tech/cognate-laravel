<?php

namespace App\Observers;

use App\Models\JournalEntry;
use App\Models\Seedling;

/** Writes a journal line for each seedling event, so the order PHP fired them stays visible. */
class SeedlingObserver
{
    public function created(Seedling $seedling): void
    {
        JournalEntry::create(['topic' => 'seedling.created', 'subject' => $seedling->tag]);
    }

    public function updated(Seedling $seedling): void
    {
        JournalEntry::create(['topic' => 'seedling.updated', 'subject' => $seedling->tag.' at '.$seedling->height_mm.' mm']);
    }

    public function saved(Seedling $seedling): void
    {
        JournalEntry::create(['topic' => 'seedling.saved', 'subject' => $seedling->tag]);
    }
}
