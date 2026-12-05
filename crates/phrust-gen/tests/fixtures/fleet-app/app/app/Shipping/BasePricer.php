<?php

declare(strict_types=1);

namespace App\Shipping;

use App\Shipping\Contracts\Pricer;
use App\Shipping\Contracts\Rounder;
use InvalidArgumentException;

/** Grams times a per-gram rate, rounded by the zone's rounder and capped; subclasses set the rate. */
abstract class BasePricer implements Pricer
{
    protected const CAPS = ['metro' => 4000, 'rural' => 9000];

    public function price(Quote $quote): Priced
    {
        $rounder = $this->rounderFor($quote->zone);
        $cents = $rounder->round($quote->grams * $this->perGram());

        $cap = $this->capFor($quote->zone);
        if ($cap === null) {
            throw new InvalidArgumentException("No cap for zone {$quote->zone}");
        }

        return new Priced(min($cents, $cap), $rounder->describe());
    }

    protected function rounderFor(string $zone): Rounder
    {
        $class = config("shipping.rounding.{$zone}");
        if (! $class) {
            throw new InvalidArgumentException("Unknown zone {$zone}");
        }

        return app($class);
    }

    private function capFor(string $zone): ?int
    {
        return self::CAPS[$zone] ?? null;
    }

    abstract protected function perGram(): int;
}
