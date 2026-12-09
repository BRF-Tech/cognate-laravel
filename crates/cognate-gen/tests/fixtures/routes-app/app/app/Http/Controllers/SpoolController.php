<?php

namespace App\Http\Controllers;

class SpoolController
{
    public function store(): string
    {
        return 'route POST route-methods/spools/new';
    }

    public function show(string $spool): string
    {
        return 'route GET|HEAD route-methods/spools/{spool} spool='.$spool;
    }
}
