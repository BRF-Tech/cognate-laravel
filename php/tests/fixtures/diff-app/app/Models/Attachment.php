<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Attachment extends Model
{
    protected $fillable = ['name', 'size', 'sha256', 'path'];

    protected $hidden = ['path'];
}
