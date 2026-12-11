<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): it overrides `mergeVisible()`, so which columns its JSON has isn't provable from its source. */
class Prism extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    public function mergeVisible(array $visible)
    {
        $this->visible = array_merge($this->visible, $visible, ['label']);

        return $this;
    }
}
