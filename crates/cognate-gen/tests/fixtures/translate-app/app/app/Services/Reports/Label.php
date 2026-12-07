<?php

declare(strict_types=1);

namespace App\Services\Reports;

/** Used by the Livewire component and named by a controller: the Rust app keeps it. */
final class Label
{
    public static function of(string $what): string
    {
        return ucfirst($what);
    }
}
