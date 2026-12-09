<?php

namespace App\Http\Controllers;

class ReelController
{
    public function wind(string $reel): string
    {
        return 'route GET|HEAD route-methods/reels/{reel}/wind reel='.$reel;
    }

    public function step(string $reel, string $step): string
    {
        return 'route GET|HEAD route-methods/reels/{reel}/{step} reel='.$reel.' step='.$step;
    }
}
