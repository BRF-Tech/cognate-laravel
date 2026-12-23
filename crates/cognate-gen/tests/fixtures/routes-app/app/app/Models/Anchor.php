<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Anchor extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    public function barge()
    {
        return $this->belongsTo(Barge::class);
    }
}
