<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Attributes\Table;
use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema, model:show listing every column: `#[Table]` names only the table model:show reports, so the model stays generated. */
#[Table('tassets')]
class Tasset extends Model
{
    public $timestamps = false;
}
