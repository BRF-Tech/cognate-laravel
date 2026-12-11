<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): it overrides `mergeHidden()`, so which columns its JSON has isn't provable from its source. */
class Drape extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    public function mergeHidden(array $hidden)
    {
        $this->hidden = array_merge($this->hidden, $hidden, ['code']);

        return $this;
    }
}
