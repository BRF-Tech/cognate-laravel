<?php

namespace App\Http\Controllers;

use App\Models\AccessKey;

/**
 * Queries on the `$hidden` `digest` column: a filter and an order by it (plain SQL in PHP), and
 * two that return its values (`pluck()`, and `get()` of the column, whose JSON leaves it out).
 */
class AccessKeyController
{
    public function byDigest(string $digest)
    {
        return AccessKey::query()->where('digest', $digest)->orderBy('digest')->get(['id']);
    }

    public function digests()
    {
        return AccessKey::query()->pluck('digest');
    }

    public function listing()
    {
        return AccessKey::query()->orderBy('id')->get(['id', 'digest']);
    }
}
