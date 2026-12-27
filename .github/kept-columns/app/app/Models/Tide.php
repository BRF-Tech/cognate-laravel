<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

// A model on the second connection of config/database.php, which has a database of its own.
class Tide extends Model
{
    protected $connection = 'reporting';

    protected $table = 'lanterns';
}
