<?php

declare(strict_types=1);

namespace App\Services\Text;

/**
 * Cell cleaning: a parameter reassigned in place, a `??` whose default can throw, and
 * number_format on ints and floats.
 */
final class Cleaner
{
    public function text(mixed $value): ?string
    {
        $value = trim((string) $value);

        return $value === '' ? null : $value;
    }

    /** @param list<array{value: mixed, label?: string}> $options */
    public static function labels(array $options): array
    {
        $map = [];
        foreach ($options as $option) {
            $map[$option['value']] = $option['label'] ?? (string) $option['value'];
        }

        return $map;
    }

    public static function amounts(int $cents, float $rate): array
    {
        return [
            'int' => number_format($cents),
            'hundreds' => number_format($cents, -2, ',', '.'),
            'rate' => number_format($rate, 3),
            'mixed' => number_format($cents * $rate, 2, ',', ' '),
        ];
    }
}
