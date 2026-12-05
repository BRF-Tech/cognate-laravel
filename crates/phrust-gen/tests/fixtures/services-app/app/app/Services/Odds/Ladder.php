<?php

declare(strict_types=1);

namespace App\Services\Odds;

use InvalidArgumentException;

/**
 * Rungs with weights, frozen into running shares: a number in [0, 1) picks the first rung
 * whose share is above it.
 */
final class Ladder
{
    /**
     * @param  list<array{name: string, weight: float, upto: float}>  $rungs
     */
    public function __construct(
        public readonly array $rungs,
        public readonly float $total,
    ) {}

    /**
     * @param  list<array{name: string, weight: int|float}>  $rows
     */
    public static function fromRows(array $rows): self
    {
        $kept = array_values(array_filter($rows, fn (array $r): bool => ((float) ($r['weight'] ?? 0)) > 0));
        $total = (float) array_sum(array_map(fn (array $r): float => (float) $r['weight'], $kept));
        if ($total <= 0.0) {
            throw new InvalidArgumentException('A ladder needs a rung with a positive weight.');
        }
        $rungs = [];
        $acc = 0.0;
        foreach ($kept as $r) {
            $acc += (float) $r['weight'];
            $rungs[] = ['name' => (string) $r['name'], 'weight' => (float) $r['weight'], 'upto' => $acc / $total];
        }

        return new self($rungs, $total);
    }

    public function pick(float $x): int
    {
        foreach ($this->rungs as $i => $rung) {
            if ($x < $rung['upto']) {
                return $i;
            }
        }

        return count($this->rungs) - 1;
    }

    public function nameAt(int $i): string
    {
        return $this->rungs[$i]['name'];
    }

    public function find(string $name): ?int
    {
        foreach ($this->rungs as $i => $rung) {
            if ($rung['name'] === $name) {
                return $i;
            }
        }

        return null;
    }

    public function summary(): string
    {
        $parts = [];
        foreach ($this->rungs as $rung) {
            $parts[] = $rung['name'].'='.number_format($rung['upto'] * 100, 2).'%';
        }

        return implode(', ', $parts).' of '.$this->total;
    }
}
