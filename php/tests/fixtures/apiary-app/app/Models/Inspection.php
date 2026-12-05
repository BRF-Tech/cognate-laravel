<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/**
 * An inspection of a hive, in the apiary's schema. The central schema has a table of the same
 * name and columns (the inspections the association plans): a write that runs outside the tenant
 * lands there without an error.
 */
class Inspection extends Model
{
    protected $fillable = ['hive', 'note'];
}
