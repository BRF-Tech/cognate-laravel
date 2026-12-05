<?php

declare(strict_types=1);

namespace App\Services\Tally;

/**
 * A counter that moves on every read: `?:` reads its left side once, methods with a return type
 * fail when they fall off their end, and the interface's method names its parameter otherwise.
 */
final class Turnstile extends Gate implements Counter
{
    private int $passed = 0;

    /** The interface calls this parameter `$by`. */
    public function step(int $amount): int
    {
        $this->passed = $this->passed + $amount;

        return $this->passed;
    }

    /** The count before this pass. */
    public function pass(): int
    {
        $before = $this->passed;
        $this->passed = $this->passed + 1;

        return $before;
    }

    /** The count before this pass, or `$fallback` when it was zero: one pass either way. */
    public function passOr(int $fallback): int
    {
        return $this->pass() ?: $fallback;
    }

    /** The next pass's label, or `$none` for the first: one pass either way. */
    public function label(string $none): string
    {
        return $this->numbered() ?: $none;
    }

    public function passed(): int
    {
        return $this->passed;
    }

    /** `$n` when it is positive; otherwise PHP's return type check fails. */
    public function upTo(int $n): int
    {
        if ($n > 0) {
            return $n;
        }
    }

    /** A nullable return type fails too: falling off isn't returning null. */
    public function maybeUpTo(int $n): ?int
    {
        if ($n > 0) {
            return $n;
        }
    }

    /** Without a return type, falling off returns null. */
    public function loose(int $n)
    {
        if ($n > 0) {
            return $n;
        }
    }

    private function numbered(): string
    {
        $n = $this->pass();

        return $n === 0 ? '' : 'pass '.$n;
    }
}
