<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class TraitPoster extends Model
{
    use ShowsKey;

    public $timestamps = false;

    protected $table = 'posters';
}
