<?php

namespace App\Models\Concerns;

/**
 * Casts a model takes from a trait, on a model model:show reported in full: model:show reports
 * each cast, the model's own source declares none of them. Every read of a cast reads the one
 * model:show reported.
 */
trait HasHeirletCasts
{
    protected function casts(): array
    {
        return [
            'hnote' => 'encrypted',
            'hpin' => 'hashed',
            'hlist' => 'array',
            'hat' => 'datetime',
        ];
    }
}
