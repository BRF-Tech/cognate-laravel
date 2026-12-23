<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;

class Cup extends Model
{
    protected $table = 'kegs';

    protected $fillable = ['name', 'kind', 'qty', 'ok', 'due', 'opts', 'pin'];

    protected $visible = ['id', 'name', 'qty'];
}
