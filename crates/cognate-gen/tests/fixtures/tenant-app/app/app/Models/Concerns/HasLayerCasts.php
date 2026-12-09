<?php

namespace App\Models\Concerns;

/** The `layers` column's cast, declared by a trait rather than the model. */
trait HasLayerCasts
{
    protected function casts(): array
    {
        return [
            'layers' => 'array',
        ];
    }
}
