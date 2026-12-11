<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Attributes\Scope;
use Illuminate\Database\Eloquent\Builder;
use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema, model:show listing every column: a local scope declared with `#[Scope]`, an attribute on a method the generator doesn't read, so PHP keeps the model. */
class Poleyn extends Model
{
    public $timestamps = false;

    #[Scope]
    protected function plain(Builder $query): void
    {
        $query->where('label', 'plain');
    }
}
