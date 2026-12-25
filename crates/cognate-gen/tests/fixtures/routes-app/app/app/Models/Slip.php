<?php

namespace App\Models;

use App\Observers\SlipObserver;
use Illuminate\Database\Eloquent\Attributes\ObservedBy;
use Illuminate\Database\Eloquent\Model;

#[ObservedBy(SlipObserver::class)]
class Slip extends Model
{
    protected $guarded = [];

    public $timestamps = false;
}
