<?php

namespace App\Models\Scopes;

use Illuminate\Database\Eloquent\Builder;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Scope;

/** Keeps the rows whose `live` is 1. */
class LiveScope implements Scope
{
    public function apply(Builder $builder, Model $model): void
    {
        $builder->where('live', 1);
    }
}
