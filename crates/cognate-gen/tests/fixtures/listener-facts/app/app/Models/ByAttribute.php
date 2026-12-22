<?php

namespace App\Models;

use App\Observers\NoteObserver;
use Illuminate\Database\Eloquent\Attributes\ObservedBy;
use Illuminate\Database\Eloquent\Model;

/** Observed by an attribute. */
#[ObservedBy(NoteObserver::class)]
class ByAttribute extends Model
{
}
