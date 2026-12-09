<?php

namespace App\Http\Controllers;

class PlyController
{
    public function show(string $ply, string $fold): string
    {
        return 'route GET|HEAD route-methods/plies/{ply}-{fold} ply='.$ply.' fold='.$fold;
    }
}
