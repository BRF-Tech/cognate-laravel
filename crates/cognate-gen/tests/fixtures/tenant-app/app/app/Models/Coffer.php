<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Casts\AsEncryptedCollection;
use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): security casts only its own `$casts` declares, on `text` columns: `encrypted` (`cipher`), `AsEncryptedCollection` (`bundle`), `hashed` (`pass`) and `encrypted:array` (`ledger`). */
class Coffer extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    protected $casts = [
        'cipher' => 'encrypted',
        'bundle' => AsEncryptedCollection::class,
        'pass' => 'hashed',
        'ledger' => 'encrypted:array',
    ];
}
