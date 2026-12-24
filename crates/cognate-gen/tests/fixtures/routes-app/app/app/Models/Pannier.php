<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Pannier extends Model
{
    public $timestamps = false;

    protected $table = 'satchels';

    protected $guarded = [];

    protected $visible = ['id', 'label', 'note', 'origin'];

    public function depot()
    {
        return $this->belongsTo(Depot::class);
    }

    public function origin()
    {
        return $this->belongsTo(Depot::class, 'depot_id');
    }
}
