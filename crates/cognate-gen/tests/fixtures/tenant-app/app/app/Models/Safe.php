<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Casts\AsEncryptedArrayObject;
use Illuminate\Database\Eloquent\Casts\AsEncryptedCollection;
use Illuminate\Database\Eloquent\Model;

/** Central (outside any tenant): encrypted casts on PostgreSQL text and jsonb columns; `token` and `stash` have casts model:show doesn't report. */
class Safe extends Model
{
    protected $guarded = [];

    protected function casts(): array
    {
        return [
            'secret' => 'encrypted',
            'vault' => AsEncryptedArrayObject::class,
            'bag' => AsEncryptedCollection::class,
            'doc' => 'encrypted',
            'token' => 'encrypted',
            'stash' => AsEncryptedCollection::class,
        ];
    }
}
