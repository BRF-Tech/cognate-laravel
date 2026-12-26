<?php

namespace App\Services;

// Calls whose last argument changes the answer.
class Arguments
{
    public function present(): mixed
    {
        return config('probe.present', 'fallback');
    }

    public function absent(): mixed
    {
        return config('probe.absent', 'fallback');
    }

    public function absentAlone(): mixed
    {
        return config('probe.absent');
    }

    public function absentFile(): mixed
    {
        return config('nowhere.absent', 'fallback');
    }

    public function under(): mixed
    {
        return config('probe.present.under', 'fallback');
    }

    public function nothing(): mixed
    {
        return config('probe.nothing', 'fallback');
    }

    public function item(): mixed
    {
        return config('probe.list.1', 'fallback');
    }

    public function pastItems(): mixed
    {
        return config('probe.list.2', 'fallback');
    }

    public function items(): mixed
    {
        return config('probe.list', 'fallback');
    }

    public function branch(): mixed
    {
        return config('probe.branch', 'fallback');
    }

    public function computed(): mixed
    {
        return config('probe.computed', 'fallback');
    }

    public function named(): mixed
    {
        return config('probe.named');
    }

    public function fromEnv(): mixed
    {
        return config('probe.unset');
    }

    public function count(): int
    {
        return count(['a' => ['b', 'c']]);
    }

    public function countDeep(): int
    {
        return count(['a' => ['b', 'c']], 1);
    }

    public function sizeDeep(): int
    {
        return sizeof(['a' => ['b', 'c']], COUNT_RECURSIVE);
    }

    public function encode(): mixed
    {
        return json_encode([['a']], 0);
    }

    public function encodeDepth(): mixed
    {
        return json_encode([['a']], 0, 1);
    }

    public function decode(): mixed
    {
        return json_decode('[[1]]', true);
    }

    public function decodeDepth(): mixed
    {
        return json_decode('[[1]]', true, 1);
    }

    public function decodeFlags(): mixed
    {
        return json_decode('[12345678901234567890]', true, 512, JSON_BIGINT_AS_STRING);
    }

    public function keys(): mixed
    {
        return array_keys(['a' => 1, 'b' => 2], 2);
    }

    public function flags(): mixed
    {
        return array_unique(['1', '01', 'a'], SORT_NUMERIC);
    }
}
