<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Locker extends Model
{
    public $timestamps = false;

    protected $table = 'lockers';

    protected $fillable = ['name', 'token', 'uses', 'code'];

    protected $hidden = ['token', 'uses', 'code'];

    protected $casts = ['code' => 'encrypted'];

    public function getCaptionAttribute(): string
    {
        return strtoupper($this->name);
    }
}
