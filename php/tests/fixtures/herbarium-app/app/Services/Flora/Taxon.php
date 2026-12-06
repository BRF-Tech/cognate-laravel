<?php

declare(strict_types=1);

namespace App\Services\Flora;

/**
 * A taxon a herbarium's sheets are filed under: a value object (no method changes it).
 */
final class Taxon
{
    /** @var array<string, array{0:string,1:string,2:string}> code => [genus, species, family] */
    public const KNOWN = [
        'OSM' => ['Osmunda', 'regalis', 'Osmundaceae'],
        'DRO' => ['Drosera', 'rotundifolia', 'Droseraceae'],
        'LIN' => ['Linnaea', 'borealis', 'Caprifoliaceae'],
    ];

    public function __construct(
        public readonly string $code,
        public readonly string $genus,
        public readonly string $species,
        public readonly string $family,
    ) {}

    /** The taxon a sheet code names (any case), or null for a code no sheet uses. */
    public static function find(string $code): ?self
    {
        $key = strtoupper($code);
        $row = self::KNOWN[$key] ?? null;
        if ($row === null) {
            return null;
        }

        return new self($key, $row[0], $row[1], $row[2]);
    }

    public function binomial(): string
    {
        return $this->genus.' '.$this->species;
    }

    public function isFern(): bool
    {
        return $this->family === 'Osmundaceae';
    }

    /** How many sheets of this taxon one loan may take: ferns are fragile. */
    public function loanLimit(int $requested): int
    {
        return min($requested, $this->isFern() ? 2 : 5);
    }
}
