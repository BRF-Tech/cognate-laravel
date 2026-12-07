<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** One line of the greenhouse journal, in the order things happened. */
class JournalEntry extends Model
{
    protected $fillable = ['topic', 'subject'];
}
