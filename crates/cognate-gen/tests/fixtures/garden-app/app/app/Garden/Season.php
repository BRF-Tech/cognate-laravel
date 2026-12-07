<?php

namespace App\Garden;

/** The garden's seasons, by month of the year. */
final class Season
{
    public static function of(int $month): string
    {
        return match (true) {
            $month >= 3 && $month <= 5 => 'spring',
            $month >= 6 && $month <= 8 => 'summer',
            $month >= 9 && $month <= 11 => 'autumn',
            default => 'winter',
        };
    }
}
