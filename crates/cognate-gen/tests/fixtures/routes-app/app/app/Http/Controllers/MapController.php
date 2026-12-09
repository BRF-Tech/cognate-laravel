<?php

namespace App\Http\Controllers;

class MapController
{
    public function store(): string
    {
        return 'route POST route-methods/maps/new';
    }

    public function show(?string $map = null): string
    {
        return 'route GET|HEAD route-methods/maps/{map?} map='.$map;
    }
}
