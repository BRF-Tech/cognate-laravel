<?php

namespace App\Models\Concerns;

use Illuminate\Database\Eloquent\Casts\AsCollection;

/** A cast a model takes from a trait: model:show reports it, the model's own source doesn't declare it. */
trait HasGalleyCasts
{
    protected function casts(): array
    {
        return ['stores' => AsCollection::class];
    }
}
