<?php

declare(strict_types=1);

namespace App\Services\Mosaic;

use App\Services\Random\Stream;

/**
 * A 3x3 tray: a shuffled bag of tiles read at three offsets, rated on fixed rows with a wild tile.
 */
final class Tray
{
    /** @var list<array{0:int,1:int,2:int}> */
    public const ROWS = [[0, 0, 0], [1, 1, 1], [2, 2, 2], [0, 1, 2], [2, 1, 0]];

    public const WILD = 'W';

    /**
     * @param  array<string, int>  $bag  tile => copies
     * @param  array<string, list<float>>  $worth  tile => [x2, x3]
     */
    public function __construct(
        public readonly array $bag,
        public readonly array $worth,
        public readonly float $scale = 1.0,
    ) {}

    /** @return list<list<string>> [column][row] */
    public function lay(Stream $stream): array
    {
        $bag = [];
        foreach ($this->bag as $tile => $copies) {
            for ($i = 0; $i < $copies; $i++) {
                $bag[] = $tile;
            }
        }
        for ($i = count($bag) - 1; $i > 0; $i--) {
            $j = (int) ($stream->next() * ($i + 1));
            if ($j > $i) {
                $j = $i;
            }
            [$bag[$i], $bag[$j]] = [$bag[$j], $bag[$i]];
        }
        $n = count($bag);
        $columns = [];
        for ($c = 0; $c < 3; $c++) {
            $at = (int) ($stream->next() * $n);
            $column = [];
            for ($r = 0; $r < 3; $r++) {
                $column[] = $bag[($at + $r) % $n];
            }
            $columns[] = $column;
        }

        return $columns;
    }

    /**
     * @param  list<list<string>>  $columns
     */
    public function rate(array $columns, int $factor): Reading
    {
        $matches = [];
        $sum = 0.0;
        foreach (self::ROWS as $index => $row) {
            $base = null;
            $count = 0;
            for ($c = 0; $c < 3; $c++) {
                $cell = $columns[$c][$row[$c]];
                if ($base === null && $cell !== self::WILD) {
                    $base = $cell;
                }
                if ($cell === self::WILD || $cell === $base) {
                    $count++;
                } else {
                    break;
                }
            }
            if ($base !== null && $count >= 2 && isset($this->worth[$base])) {
                $x = $this->worth[$base][$count - 2] * $this->scale;
                $matches[] = ['row' => $index, 'tile' => $base, 'count' => $count, 'x' => round($x, 3)];
                $sum += $x;
            }
        }

        return new Reading(
            columns: $columns,
            matches: $matches,
            ratio: round($sum, 4),
            points: (int) round($sum * $factor),
            grade: Grade::forRatio($sum),
        );
    }

    public function roll(Stream $stream, int $factor): Reading
    {
        return $this->rate($this->lay($stream), $factor);
    }
}
