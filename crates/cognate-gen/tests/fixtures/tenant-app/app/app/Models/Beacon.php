<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): it overrides `makeVisible()`, so which columns its JSON has isn't provable from its source. */
class Beacon extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    public function makeVisible($attributes)
    {
        $this->hidden = array_values(array_diff($this->hidden, (array) $attributes, ['code']));

        return $this;
    }
}
