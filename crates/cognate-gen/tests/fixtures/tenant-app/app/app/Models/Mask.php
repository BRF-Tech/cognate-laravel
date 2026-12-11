<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): its literal `$visible` names `id` and `label`, so PHP's JSON leaves `code` out. */
class Mask extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    protected $visible = ['id', 'label'];
}
