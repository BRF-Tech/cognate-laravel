<?php

namespace App\Models;

use App\Models\Concerns\OnCentralConnection;
use Illuminate\Database\Eloquent\Model;

/**
 * On the central connection through a trait: cognate-facts keeps its central columns although
 * the tenant table of the same name has more.
 */
class Sigil extends Model
{
    use OnCentralConnection;
}
