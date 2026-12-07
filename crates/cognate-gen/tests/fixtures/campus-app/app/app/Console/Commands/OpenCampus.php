<?php

namespace App\Console\Commands;

use App\Models\Campus;
use App\Models\Desk;
use App\Models\Label;
use App\Models\Room;
use Illuminate\Console\Command;

/** Opens a campus: the tenant, its rooms, and a desk for every label. Runs again without harm. */
class OpenCampus extends Command
{
    protected $signature = 'campus:open {code : The campus key}';

    protected $description = 'Open a campus and furnish it.';

    public function handle(): int
    {
        $campus = Campus::firstOrCreate(['id' => $this->argument('code')], ['name' => 'North Campus']);

        $campus->run(function (): void {
            Room::query()->firstOrCreate(['code' => 'R1'], ['seats' => 30]);
            Room::query()->where('seats', '<', 10)->update(['seats' => 10]);
            tenancy()->central(function (): void {
                Label::query()->firstOrCreate(['name' => 'Front']);
            });
        });

        Desk::assignTo($campus->getKey());

        $this->info('Campus open: '.$campus->getKey());

        return self::SUCCESS;
    }
}
