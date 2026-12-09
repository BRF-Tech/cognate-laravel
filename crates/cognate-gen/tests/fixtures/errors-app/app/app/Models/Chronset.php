<?php

namespace App\Models;

use App\Models\Concerns\HasChronsetCasts;
use Illuminate\Database\Eloquent\Model;

/**
 * A model model:show reported no attributes for, as for a table it can't read (a tenant's).
 * The change check of a date column trusts the `datetime` cast of the model's own `$casts`
 * (`xstamp`) when the schema gives the column a date type, and nothing else: not a cast the
 * trait's `casts()` adds (`ystamp`), not one on a column of a type the generator doesn't map
 * (`zstamp`), and not `created_at`, which only `getDates()` makes a date attribute.
 */
class Chronset extends Model
{
    use HasChronsetCasts;

    protected $guarded = [];

    protected $casts = [
        'xstamp' => 'datetime',
        'zstamp' => 'datetime',
    ];
}
