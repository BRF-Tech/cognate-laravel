<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): it overrides `getArrayableItems()`, so which columns its JSON has isn't provable from its source. */
class Tabard extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    protected function getArrayableItems(array $values)
    {
        return array_diff_key(parent::getArrayableItems($values), ['code' => true]);
    }
}
