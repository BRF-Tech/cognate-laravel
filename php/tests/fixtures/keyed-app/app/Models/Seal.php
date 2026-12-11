<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** Resolves its own route binding (resolveRouteBinding() override). */
class Seal extends Model
{
    protected $fillable = ['mark', 'label'];

    public function resolveRouteBinding($value, $field = null)
    {
        return $this->where('mark', strtolower((string) $value))->firstOrFail();
    }
}
