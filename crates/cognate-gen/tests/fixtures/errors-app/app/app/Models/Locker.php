<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Casts\AsEncryptedArrayObject;
use Illuminate\Database\Eloquent\Casts\AsEncryptedCollection;
use Illuminate\Database\Eloquent\Model;

/** A column per cast whose write Eloquent transforms for security, beside a plain one. */
class Locker extends Model
{
    protected $guarded = [];

    protected function casts(): array
    {
        return [
            'secret' => 'encrypted',
            'tags' => 'encrypted:array',
            'jnote' => 'encrypted:json',
            'items' => 'encrypted:collection',
            'shape' => 'encrypted:object',
            'vault' => AsEncryptedArrayObject::class,
            'bag' => AsEncryptedCollection::class,
            'pin' => 'hashed',
        ];
    }
}
