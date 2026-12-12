<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\SoftDeletes;

/** Soft-deleted through `SoftDeletes` on its own class. */
class Trashlet extends Model
{
    use SoftDeletes;

    protected $guarded = [];

    public static function codeRows()
    {
        return static::query()->where('code', 'a')->get();
    }
}
