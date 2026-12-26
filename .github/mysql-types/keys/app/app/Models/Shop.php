<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Relations\HasMany;
use Illuminate\Database\Eloquent\Model;

class Shop extends Model
{
    public $timestamps = false;

    protected $table = 'shops';

    public $incrementing = false;

    protected $keyType = 'string';

    protected $fillable = ['id', 'name', 'code', 'type'];

    public function items(): HasMany
    {
        return $this->hasMany(Item::class);
    }
}
