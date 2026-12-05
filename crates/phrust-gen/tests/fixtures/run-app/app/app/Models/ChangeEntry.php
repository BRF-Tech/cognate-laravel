<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** What the change log records; not observed itself. */
class ChangeEntry extends Model
{
    protected $fillable = ['subject_type', 'subject_id'];
}
