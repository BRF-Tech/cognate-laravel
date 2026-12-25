<?php

declare(strict_types=1);

namespace App\Weaving;

use App\Weaving\Contracts\Knot;
use App\Weaving\Contracts\Loom;
use InvalidArgumentException;

/** Writes a part of 2^32 as text and ties it with the zone's knot. */
abstract class BaseLoom implements Loom
{
    public function draft(int $part, string $zone): Draft
    {
        $share = sprintf('%.12f', $part / 4294967296);
        $label = sprintf('%s %05d %x %.6f%%', $this->name(), $part, $part, $part / 7);

        return new Draft($share, $label, $this->knotFor($zone)->tie('ab'));
    }

    protected function knotFor(string $zone): Knot
    {
        $class = config("weaving.knots.{$zone}");
        if (! $class) {
            throw new InvalidArgumentException("No knot for {$zone}");
        }

        return app($class);
    }

    abstract protected function name(): string;
}
