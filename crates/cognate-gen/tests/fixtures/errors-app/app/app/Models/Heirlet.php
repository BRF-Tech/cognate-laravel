<?php

namespace App\Models;

use App\Models\Concerns\HasHeirletCasts;
use App\Observers\HeirletObserver;
use Illuminate\Database\Eloquent\Attributes\ObservedBy;
use Illuminate\Database\Eloquent\Model;

/**
 * A model whose casts come from a trait (`HasHeirletCasts`), with a `created` observer that logs
 * `getAttributes()` and an `updated` one that logs each update that wrote a row.
 */
#[ObservedBy(HeirletObserver::class)]
class Heirlet extends Model
{
    use HasHeirletCasts;

    protected $guarded = [];
}
