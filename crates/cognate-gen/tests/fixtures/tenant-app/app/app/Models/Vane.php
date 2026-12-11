<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): it overrides `makeVisibleIf()`, so which columns its JSON has isn't provable from its source. */
class Vane extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    public function makeVisibleIf($condition, $attributes)
    {
        if (value($condition, $this)) {
            $this->hidden = array_values(array_diff($this->hidden, (array) $attributes, ['code']));
        }

        return $this;
    }
}
