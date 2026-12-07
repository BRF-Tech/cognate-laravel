<?php

declare(strict_types=1);

namespace App\Shipping;

use App\Models\Depot;
use App\Models\Parcel;

/** Prices a shipment with the tariff it names and books a slot at the first depot. */
final class ShippingDesk
{
    public function __construct(private readonly TariffBook $book) {}

    public function quote(string $tariffId, string $zone, int $grams): array
    {
        $tariff = $this->book->lookup($tariffId);
        if ($tariff === null) {
            throw new UnknownTariff;
        }
        $pricer = app($tariff->pricerClass());
        $priced = $pricer->price(new Quote($zone, $grams));

        $manifest = $this->manifestFor($zone);
        $lead = $manifest->parcel('A1');

        $depot = Depot::query()->whereKey(1)->first();
        $depot->decrement('slots');

        $oversize = $grams > 20000;
        if ($zone === 'metro') {
            $oversize = false;
        }

        return [
            'oversize' => $oversize,
            'tariff' => $tariff->id(),
            'cents' => $priced->cents,
            'rounder' => $priced->rounder,
            'lead' => $lead?->label,
            'route' => $manifest->route,
        ];
    }

    private function manifestFor(string $zone): Manifest
    {
        $parcels = Parcel::query()->orderBy('id')->get();
        $gramsByLabel = [];
        foreach ($parcels as $parcel) {
            $gramsByLabel[$parcel->label] = $parcel->grams;
        }

        return new Manifest($zone, $gramsByLabel, $parcels->keyBy('label'));
    }
}
