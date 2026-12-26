<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;
use Illuminate\Database\Eloquent\SoftDeletes;

class Guest extends Model
{
    use SoftDeletes;

    public $timestamps = false;

    protected $fillable = ['tag', 'kind', 'score'];

    public function flags(): HasMany
    {
        return $this->hasMany(Flag::class, 'tag', 'tag');
    }
}
