<?php

declare(strict_types=1);

namespace App\Shipping;

use App\Shipping\Contracts\Tariff;

/** The tariffs the service provider puts in at boot, by identifier. */
final class TariffBook
{
    /** @var array<string, Tariff> */
    private array $entries = [];

    public function add(Tariff $tariff): void
    {
        $this->entries[$tariff->id()] = $tariff;
    }

    public function lookup(string $id): ?Tariff
    {
        return $this->entries[$id] ?? null;
    }
}
