<?php

declare(strict_types=1);

namespace App\Services\Reports;

use Illuminate\Support\Collection;

/** Used only by a Livewire component: its methods run in PHP, behind the forwarded routes. */
class Tally
{
    public function total(Collection $rows): int
    {
        return (int) $rows->sum();
    }

    public function scaled(int $n, int $factor): int
    {
        return $n * $factor;
    }
}
