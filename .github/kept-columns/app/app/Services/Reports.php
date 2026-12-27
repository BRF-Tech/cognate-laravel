<?php

namespace App\Services;

use App\Models\Lantern;
use App\Models\Tide;

class Reports
{
    public function kept(string $name): int
    {
        return Tide::query()->where('name', $name)->count();
    }

    public function renamed(string $name): int
    {
        Lantern::query()->where('name', $name)->update(['name' => 'here']);

        return Lantern::on('reporting')->where('name', $name)->update(['name' => 'there']);
    }
}
