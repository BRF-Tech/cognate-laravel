<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): it overrides `setVisible()`, so which columns its JSON has isn't provable from its source. */
class Visor extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    public function setVisible(array $visible)
    {
        $this->visible = array_values(array_diff($visible, ['code']));

        return $this;
    }
}
