<?php

declare(strict_types=1);

namespace App\Shipping;

use App\Models\Parcel;
use Illuminate\Support\Collection;

/** A route's parcels by label, with their weights. */
final class Manifest
{
    /**
     * @param  array<string, int>  $gramsByLabel
     * @param  Collection<string, Parcel>  $byLabel
     */
    public function __construct(
        public readonly string $route,
        public readonly array $gramsByLabel,
        public readonly Collection $byLabel,
    ) {}

    public function parcel(string $label): ?Parcel
    {
        return $this->byLabel->get($label);
    }
}
