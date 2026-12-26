<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** The rows of buoys in the reporting database, whatever the current connection is. */
class Logbook extends Model
{
    protected $table = 'buoys';

    protected $connection = 'reporting';

    protected $guarded = [];
}
