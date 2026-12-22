<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Attributes\Fillable;
use Illuminate\Database\Eloquent\Model;

/** Fills `label` and `note`, by its attribute. */
#[Fillable(['label', 'note'])]
class Marked extends Model
{
    protected $table = 'markeds';
}
