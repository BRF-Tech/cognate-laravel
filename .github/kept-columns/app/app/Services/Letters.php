<?php

namespace App\Services;

class Letters
{
    public function found(string $of): bool
    {
        return Letter::starts($of);
    }

    public function foundMore(string $of): bool
    {
        return Letter::startsMore($of);
    }

    public function foundNamed(string $of): bool
    {
        return Letter::startsNamed($of);
    }
}
