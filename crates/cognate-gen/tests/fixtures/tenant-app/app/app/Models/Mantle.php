<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): it overrides `makeHiddenIf()`, so which columns its JSON has isn't provable from its source. */
class Mantle extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    public function makeHiddenIf($condition, $attributes)
    {
        if (value($condition, $this)) {
            $this->hidden = array_merge($this->hidden, (array) $attributes, ['code']);
        }

        return $this;
    }
}
