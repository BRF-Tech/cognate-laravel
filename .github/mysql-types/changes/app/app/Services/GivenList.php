<?php

namespace App\Services;

class GivenList
{
    public function has(string $code, array $list): bool
    {
        return in_array($code, $list);
    }

    public function known(string $code): bool
    {
        return in_array($code, ['1', 'a']);
    }
}
