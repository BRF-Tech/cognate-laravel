<?php

namespace App\Console\Commands;

use App\Models\Edition;
use App\Models\Librarian;
use App\Models\Patron;
use App\Models\Visit;
use Illuminate\Console\Command;

/** Fills the visit register with sample readers, each taken in by a librarian picked at random. */
class FillRegister extends Command
{
    protected $signature = 'catalog:fill-register
                            {--readers=5 : How many readers to add}
                            {--fresh : Remove the register first}';

    protected $description = 'Fill the visit register with sample readers.';

    public function handle(): int
    {
        $edition = Edition::where('active', true)->first();

        if (! $edition) {
            $this->error('No active edition of the guide.');

            return self::FAILURE;
        }

        if ($this->option('fresh')) {
            Visit::query()->delete();
            Patron::query()->delete();
            $this->warn('The register was emptied.');
        }

        $librarians = Librarian::where('active', true)->get();

        if ($librarians->isEmpty()) {
            $this->error('Nobody is on duty.');

            return self::FAILURE;
        }

        $outline = $edition->outline();
        $count = (int) $this->option('readers');

        for ($i = 0; $i < $count; $i++) {
            $librarian = $librarians->random();
            $patron = Patron::query()->create([
                'name' => 'Reader '.($i + 1),
                'librarian_id' => $librarian->id,
            ]);
            Visit::query()->create([
                'patron_id' => $patron->id,
                'librarian_id' => $librarian->id,
                'pages' => random_int(1, 40),
            ]);
        }

        $this->info("{$count} readers registered; the guide has ".count($outline).' parts.');

        return self::SUCCESS;
    }
}
