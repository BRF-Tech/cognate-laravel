<?php

namespace App\Models;

trait ShowsKey
{
    public function getIdAttribute($value)
    {
        return $value + 1000;
    }
}
