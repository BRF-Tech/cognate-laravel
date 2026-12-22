<?php

namespace App\Models\Concerns;

/** Touches its models' book. A trait can't declare `$touches`: Eloquent's model has it. */
trait TouchesBook
{
    public function initializeTouchesBook(): void
    {
        $this->touches = ['book'];
    }
}
