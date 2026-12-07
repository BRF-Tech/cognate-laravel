<?php

declare(strict_types=1);

namespace App\Services\Mosaic;

/**
 * What a tray scored.
 */
final class Reading
{
    /**
     * @param  list<list<string>>  $columns
     * @param  list<array{row:int, tile:string, count:int, x:float}>  $matches
     */
    public function __construct(
        public readonly array $columns,
        public readonly array $matches,
        public readonly float $ratio,
        public readonly int $points,
        public readonly Grade $grade,
    ) {}

    public function scored(): bool
    {
        return $this->points > 0;
    }

    public function headline(): string
    {
        return sprintf('%s: %d (x%s, %d rows)', $this->grade->value, $this->points, $this->ratio, count($this->matches));
    }
}
