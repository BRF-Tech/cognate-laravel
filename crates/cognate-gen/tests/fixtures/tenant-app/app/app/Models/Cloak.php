<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): it overrides `makeHidden()`, so which columns its JSON has isn't provable from its source. */
class Cloak extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    public function makeHidden($attributes)
    {
        $this->hidden = array_merge($this->hidden, (array) $attributes, ['code']);

        return $this;
    }
}
