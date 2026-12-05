<?php

declare(strict_types=1);

namespace App\Support;

/** Reads `t1.<base64 json>` tokens. */
final class SignedTokens
{
    public function read(string $token): mixed
    {
        $parts = explode('.', $token);
        if (count($parts) !== 2 || $parts[0] !== 't1') {
            return null;
        }

        return json_decode(base64_decode($parts[1]), true);
    }
}
