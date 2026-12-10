<?php

namespace App\Console\Commands;

use App\Models\Galley;
use Illuminate\Console\Command;

/** Prints how many entries the first galley's kept stores have (cached with a collection in it). */
class GalleyStores extends Command
{
    protected $signature = 'ferry:galley';

    protected $description = 'Print the first galley kept stores.';

    public function handle(): int
    {
        $galley = Galley::query()->first();

        if (! $galley) {
            $this->error('No galley.');

            return self::FAILURE;
        }

        $kept = $galley->storesKept();
        $this->line('Stores: '.count($kept));

        return self::SUCCESS;
    }
}
