<?php

namespace App\Services;

class Letters
{
    public function found(string $of): bool
    {
        return Letter::tryFrom($of) !== null;
    }

    public function foundMore(string $of): bool
    {
        return Letter::tryFrom($of, 'more') !== null;
    }

    public function foundNamed(string $of): bool
    {
        return Letter::tryFrom(letter: $of) !== null;
    }
}
