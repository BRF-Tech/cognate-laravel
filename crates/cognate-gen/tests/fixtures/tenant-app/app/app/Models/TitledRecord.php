<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Casts\Attribute;
use Illuminate\Database\Eloquent\Model;

/** An app base model that declares an accessor and a mutator on its models' `title` column. */
abstract class TitledRecord extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    protected function title(): Attribute
    {
        return Attribute::make(
            get: fn (?string $value) => $value === null ? null : ucfirst($value),
            set: fn (?string $value) => $value === null ? null : trim($value),
        );
    }
}
