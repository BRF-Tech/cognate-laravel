<?php

namespace App\Console\Commands;

use App\Models\Branch;
use App\Models\BranchFormat;
use App\Models\Curator;
use App\Models\Shelf;
use App\Models\Volume;
use Illuminate\Console\Command;

/** Sets up the reading room: its curator, its formats, its shelves and the volumes on them. */
class OpenReadingRoom extends Command
{
    protected $signature = 'catalog:open-room';

    protected $description = 'Set up the reading room (runs again without harm).';

    /** shelf => [capacity, title, isbn] */
    private const SHELVES = [
        'atlas' => [6, 'Atlas of Rivers', '978-0-11'],
        'verse' => [9, 'Collected Verse', '978-0-22'],
        'tides' => [4, 'Tide Tables', '978-0-33'],
    ];

    public function handle(): int
    {
        Curator::query()->updateOrCreate(
            ['email' => 'desk@reading-room.test'],
            ['name' => 'Front Desk', 'password' => 'quiet-please'],
        );

        $this->callSilently('catalog:sync-formats');

        $branch = Branch::query()->firstOrCreate(['name' => 'Harbour Road']);

        foreach (self::SHELVES as $name => [$capacity, $title, $isbn]) {
            $shelf = Shelf::query()->firstOrCreate(['name' => $name], ['open' => true]);
            $shelf->volumes()->updateOrCreate(['isbn' => $isbn], [
                'title' => $title,
                'extra' => ['capacity' => $capacity, 'room' => 'east'],
                'listed' => true,
            ]);
        }

        foreach (['978-0-11', '978-0-33'] as $isbn) {
            $volume = Volume::query()->where('isbn', $isbn)->first();
            if ($volume !== null) {
                $volume->update(['extra' => ['lang' => 'en'] + ($volume->extra ?? [])]);
            }
        }

        $onShow = ['978-0-11', '978-0-22'];
        Volume::query()->whereNotIn('isbn', $onShow)->update(['listed' => false]);
        Volume::query()->whereIn('isbn', $onShow)->update(['listed' => true]);

        BranchFormat::assignAll($branch->getKey());

        $this->info('Reading room open: '.Volume::query()->where('listed', true)->count().' volumes listed');

        return self::SUCCESS;
    }
}
