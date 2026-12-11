<?php

namespace App\Models\Concerns;

/** A trait that makes a model bind by its tag. */
trait RoutesByTag
{
    public function getRouteKeyName(): string
    {
        return 'tag';
    }
}
