<?php

namespace App\Garden;

/** What a bed is dug into. */
enum Soil: string
{
    case Clay = 'clay';
    case Sand = 'sand';
    case Loam = 'loam';

    public function holdsWater(): bool
    {
        return $this === self::Clay || $this === self::Loam;
    }
}
