<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/**
 * Its table comes from database/tenant, not database/migrations: model:show sees its columns and
 * casts only in the work copy's tenant database.
 */
class Tag extends Model
{
    protected $fillable = ['label', 'swatch', 'uses'];

    protected $casts = [
        'swatch' => 'array',
        'uses' => 'integer',
    ];

    public function display(): string
    {
        return $this->label.' ('.$this->uses.')';
    }
}
