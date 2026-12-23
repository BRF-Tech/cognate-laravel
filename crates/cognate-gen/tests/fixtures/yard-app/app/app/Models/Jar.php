<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;

class Jar extends Model
{
    protected $table = 'kegs';

    protected $fillable = ['name', 'kind', 'qty', 'ok', 'due', 'opts', 'pin'];

    protected $attributes = ['kind' => 'dry', 'qty' => 3];
}
