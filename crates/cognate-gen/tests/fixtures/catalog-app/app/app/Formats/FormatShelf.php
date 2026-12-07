<?php

namespace App\Formats;

use App\Formats\Contracts\LendingFormat;

/** The formats the enabled modules register when they boot, by key. */
final class FormatShelf
{
    /** @var array<string, LendingFormat> */
    private array $formats = [];

    public function add(LendingFormat $format): void
    {
        $this->formats[$format->key()] = $format;
    }

    /** @return array<string, LendingFormat> */
    public function all(): array
    {
        return $this->formats;
    }

    public function has(string $key): bool
    {
        return isset($this->formats[$key]);
    }
}
