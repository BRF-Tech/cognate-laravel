<?php

declare(strict_types=1);

namespace App\Http\Controllers;

class StrictController
{
    public function show(int $strict): string
    {
        return 'route GET|HEAD route-methods/stricts/{strict} strict='.$strict;
    }
}
