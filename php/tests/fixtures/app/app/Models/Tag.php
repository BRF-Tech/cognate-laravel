<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/**
 * Its table comes from database/tenant, not database/migrations.
 */
class Tag extends Model
{
    protected $fillable = ['label'];

    public function display(): string
    {
        return $this->label.' ('.$this->uses.')';
    }
}
