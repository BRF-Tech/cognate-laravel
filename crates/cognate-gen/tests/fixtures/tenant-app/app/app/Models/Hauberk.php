<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Attributes\Initialize;
use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): a method marked `#[Initialize]` runs when the model is built and merges a cast. */
class Hauberk extends Model
{
    public $timestamps = false;

    #[Initialize]
    public function primeLevel(): void
    {
        $this->mergeCasts(['level' => 'integer']);
    }
}
