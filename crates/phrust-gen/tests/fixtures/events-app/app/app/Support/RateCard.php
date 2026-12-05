<?php

namespace App\Support;

final class RateCard
{
    /**
     * @param  array<string, list<float>>  $table
     */
    public function __construct(
        public readonly array $table,
        public readonly float $scale,
    ) {}

    public static function standard(): self
    {
        return new self(['basic' => [1.0, 2.5], 'plus' => [0.5, 4.25, 10.0]], 1.5);
    }
}
