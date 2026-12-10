<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** An app base model between the app's models and Eloquent's `Model`, with no casts of its own. */
abstract class BaseRecord extends Model
{
    public $timestamps = false;

    protected $guarded = [];
}
