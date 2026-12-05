<?php

namespace App\Support;

final class FormatRegistry
{
    public function get(string $name): ?Format
    {
        return match ($name) {
            'csv' => new CsvFormat(),
            'json' => new JsonFormat(),
            default => null,
        };
    }
}
