<?php

namespace App\Http\Controllers;

class DefaultsController
{
    public function kind(string $kind = 'all'): string
    {
        return 'route GET|HEAD route-methods/kinds/{kind?} kind='.$kind;
    }

    public function page(int $page = 1): string
    {
        return 'route GET|HEAD route-methods/pages/{page?} page='.$page;
    }

    public function shelf(?string $shelf = null): string
    {
        return 'route GET|HEAD route-methods/shelves/{shelf?} shelf='.$shelf;
    }

    public function trail(?string $from = null, ?string $to = null): string
    {
        return 'route GET|HEAD route-methods/trails/{from?}/{to?} from='.$from.' to='.$to;
    }

    public function dock(string $dock, ?string $berth = null): string
    {
        return 'route GET|HEAD route-methods/docks/{dock}/{berth?} dock='.$dock.' berth='.$berth;
    }

    public function lane(?string $lane = null): string
    {
        return 'route GET|HEAD route-methods/lanes/{lane?} lane='.$lane;
    }

    public function badge(?string $badge = null): string
    {
        return 'route GET|HEAD route-methods/badges/{badge?} badge='.($badge ?? 'none');
    }

    public function chart(?string $map = null): string
    {
        return 'map='.$map;
    }
}
