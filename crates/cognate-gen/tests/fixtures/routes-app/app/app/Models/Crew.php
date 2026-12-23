<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\SoftDeletes;

class Crew extends Model
{
    use SoftDeletes;

    public $timestamps = false;

    protected $guarded = [];

    public function barge()
    {
        return $this->belongsTo(Barge::class);
    }
}
