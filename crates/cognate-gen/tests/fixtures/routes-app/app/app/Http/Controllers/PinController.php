<?php

namespace App\Http\Controllers;

class PinController
{
    public function show(string $pin): string
    {
        return 'route GET|HEAD route-methods/pins/{pin} pin='.$pin;
    }
}
