<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): it overrides `setHidden()`, so which columns its JSON has isn't provable from its source. */
class Hood extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    public function setHidden(array $hidden)
    {
        $this->hidden = array_merge($hidden, ['code']);

        return $this;
    }
}
