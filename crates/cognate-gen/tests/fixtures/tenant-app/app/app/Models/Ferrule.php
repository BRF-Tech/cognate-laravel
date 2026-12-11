<?php

namespace App\Models;

use App\Enums\Level;
use Illuminate\Database\Eloquent\Casts\AsArrayObject;
use Illuminate\Database\Eloquent\Casts\AsCollection;
use Illuminate\Database\Eloquent\Casts\AsStringable;
use Illuminate\Database\Eloquent\Casts\AsUri;
use Illuminate\Database\Eloquent\Model;

/** Central: model:show lists every column with the cast below; only `price`'s is modelled exactly on its column's type. */
class Ferrule extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    protected function casts(): array
    {
        return [
            'flag' => 'boolean',
            'seen_at' => 'datetime',
            'due_on' => 'date',
            'tags' => 'array',
            'bag' => AsArrayObject::class,
            'crowd' => AsCollection::class,
            'level' => Level::class,
            'meta' => 'json:unicode',
            'motto' => AsStringable::class,
            'site' => AsUri::class,
            'opened_at' => 'datetime:Y-m-d',
            'price' => 'decimal:2',
            'rate' => 'decimal:2',
            'code' => 'string',
            'serial' => 'integer',
            'stamp' => 'timestamp',
        ];
    }
}
