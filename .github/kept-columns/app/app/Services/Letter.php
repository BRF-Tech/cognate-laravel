<?php

namespace App\Services;

enum Letter: string
{
    case First = 'a';
    case Second = 'b';

    public static function starts(string $name): bool
    {
        $letter = self::tryFrom($name);

        return $letter?->isFirst() ?? false;
    }

    public static function startsMore(string $name): bool
    {
        $letter = self::tryFrom($name, 'more');

        return $letter?->isFirst() ?? false;
    }

    public static function startsNamed(string $name): bool
    {
        $letter = self::tryFrom(letter: $name);

        return $letter?->isFirst() ?? false;
    }

    public function isFirst(): bool
    {
        return $this === self::First;
    }
}
