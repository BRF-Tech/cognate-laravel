<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** Central: which tenant a hashed key belongs to. */
class KeyIndex extends Model
{
    protected $table = 'key_index';
}
