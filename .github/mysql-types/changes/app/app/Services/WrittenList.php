<?php

namespace App\Services;

class WrittenList
{
    public function has(string $code): bool
    {
        return in_array($code, ['1e1']);
    }

    public function finds(string $code): bool
    {
        return array_search($code, ['1e1']) !== false;
    }
}
