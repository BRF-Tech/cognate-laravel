<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** Binds by its code: getRouteKeyName() written in the model itself. */
class Badge extends Model
{
    protected $fillable = ['code', 'label'];

    public function getRouteKeyName(): string
    {
        return 'code';
    }
}
