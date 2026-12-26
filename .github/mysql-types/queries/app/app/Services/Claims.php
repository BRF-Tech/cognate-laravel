<?php

namespace App\Services;

// What a token holds, each value of the type its JSON has.
class Claims
{
    public function read(string $token): ?array
    {
        $claims = json_decode($token, true);

        return is_array($claims) ? $claims : null;
    }
}
