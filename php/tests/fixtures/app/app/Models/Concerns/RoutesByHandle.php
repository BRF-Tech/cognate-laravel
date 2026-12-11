<?php

namespace App\Models\Concerns;

/**
 * A route key from a trait: route model binding queries `handle`.
 */
trait RoutesByHandle
{
    public function getRouteKeyName(): string
    {
        return 'handle';
    }
}
