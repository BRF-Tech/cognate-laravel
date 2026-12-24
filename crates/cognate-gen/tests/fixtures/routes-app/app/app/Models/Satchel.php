<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Satchel extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    protected $hidden = ['clasp', 'depot'];

    public function depot()
    {
        return $this->belongsTo(Depot::class);
    }

    public function origin()
    {
        return $this->belongsTo(Depot::class, 'depot_id');
    }
}
