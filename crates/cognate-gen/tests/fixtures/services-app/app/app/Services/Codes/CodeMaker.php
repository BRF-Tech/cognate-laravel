<?php

declare(strict_types=1);

namespace App\Services\Codes;

/**
 * Random codes (CSPRNG): compared by shape, never byte for byte.
 */
final class CodeMaker
{
    public function make(?string $prefix, int $bytes = 4): string
    {
        $token = strtoupper(bin2hex(random_bytes($bytes)));

        return $prefix ? "{$prefix}-{$token}" : $token;
    }

    public function pin(): string
    {
        return str_pad((string) random_int(0, 9999), 4, '0', STR_PAD_LEFT);
    }

    /** Integer rules, worked out without randomness. */
    public static function arithmetic(int $a, int $b): array
    {
        return [
            'div' => $a / $b,
            'intdiv' => intdiv($a, $b),
            'mod' => $a % $b,
            'shl' => $a << 3,
            'shr' => $a >> 2,
            'and' => $a & $b,
            'xor' => $a ^ $b,
            'float' => (string) ($a / 7),
            'round' => round($a / $b, 2),
            'cmp' => $a <=> $b,
        ];
    }
}
