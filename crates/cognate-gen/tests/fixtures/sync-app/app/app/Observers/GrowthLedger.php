<?php

namespace App\Observers;

use App\Models\JournalEntry;
use App\Models\Seedling;

/** A second observer on seedlings: registered after the first, so its `saved` runs after. */
class GrowthLedger
{
    public function saved(Seedling $seedling): void
    {
        JournalEntry::create(['topic' => 'ledger.saved', 'subject' => $seedling->species]);
    }
}
