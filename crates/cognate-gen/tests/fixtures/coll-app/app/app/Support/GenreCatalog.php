<?php

declare(strict_types=1);

namespace App\Support;

/** The library's genres: a label and the aisles that hold them. */
final class GenreCatalog
{
    private const GENRES = [
        'fiction' => ['Fiction', [1, 2, 3]],
        'poetry' => ['Poetry', [4]],
    ];

    public function find(string $code): ?Genre
    {
        if (! isset(self::GENRES[$code])) {
            return null;
        }
        [$label, $aisles] = self::GENRES[$code];

        return new Genre($code, $label, $aisles);
    }
}
