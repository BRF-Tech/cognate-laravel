<?php

declare(strict_types=1);

namespace App\Weaving;

use App\Weaving\Contracts\Pattern;

/** The patterns the service provider puts in at boot, by identifier. */
final class PatternBook
{
    /** @var array<string, Pattern> */
    private array $entries = [];

    public function add(Pattern $pattern): void
    {
        $this->entries[$pattern->id()] = $pattern;
    }

    public function lookup(string $id): ?Pattern
    {
        return $this->entries[$id] ?? null;
    }
}
