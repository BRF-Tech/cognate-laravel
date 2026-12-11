<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** Binds by a column its config names: getRouteKeyName() isn't a literal. */
class Banner extends Model
{
    protected $fillable = ['code', 'label'];

    public function getRouteKeyName(): string
    {
        return config('keyed.banner_key', 'code');
    }
}
