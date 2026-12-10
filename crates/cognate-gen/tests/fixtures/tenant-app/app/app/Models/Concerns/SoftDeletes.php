<?php

namespace App\Models\Concerns;

/**
 * Not Eloquent's `SoftDeletes`: an app trait with the same short name, whose initializer merges a
 * cast the model's own source doesn't declare (`closed_at`).
 */
trait SoftDeletes
{
    public function initializeSoftDeletes(): void
    {
        $this->mergeCasts(['closed_at' => 'datetime']);
    }
}
