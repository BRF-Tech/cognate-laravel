<?php

namespace App\Models\Concerns;

/** Turns its models' timestamps off. A trait can't declare `$timestamps`: Eloquent's model has it. */
trait Timeless
{
    public function initializeTimeless(): void
    {
        $this->timestamps = false;
    }
}
