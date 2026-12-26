<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Relations\BelongsTo;
use Illuminate\Database\Eloquent\Model;

class Item extends Model
{
    public $timestamps = false;

    protected $table = 'items';

    protected $fillable = ['shop_id', 'label'];

    public function shop(): BelongsTo
    {
        return $this->belongsTo(Shop::class);
    }
}
