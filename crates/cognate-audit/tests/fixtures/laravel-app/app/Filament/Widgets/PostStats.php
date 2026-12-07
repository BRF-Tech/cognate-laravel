<?php

namespace App\Filament\Widgets;

use App\Models\Post;
use Filament\Widgets\StatsOverviewWidget;
use Filament\Widgets\StatsOverviewWidget\Stat;
use Illuminate\Support\Facades\DB;

class PostStats extends StatsOverviewWidget
{
    protected function getStats(): array
    {
        return [Stat::make('Posts', DB::select('select count(*) as c from posts')[0]->c)];
    }
}
