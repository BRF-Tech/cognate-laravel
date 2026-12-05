<?php

namespace App\Models\Concerns;

use Illuminate\Support\Str;

trait HasSlug
{
    public function slug(): string
    {
        return Str::slug($this->title);
    }
}
