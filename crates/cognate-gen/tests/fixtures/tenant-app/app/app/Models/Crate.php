<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\SoftDeletes;

/** In the tenant's schema (model:show reported no attributes): `DELETED_AT` names `archived_at`, a `character varying(255)` column, where `SoftDeletes`' `datetime` cast isn't modelled exactly. */
class Crate extends Model
{
    use SoftDeletes;

    public const DELETED_AT = 'archived_at';

    public $timestamps = false;

    protected $guarded = [];
}
