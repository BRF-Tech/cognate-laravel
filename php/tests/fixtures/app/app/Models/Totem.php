<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/**
 * The tenancy config's tenant model, so a central model: cognate-facts keeps its central columns
 * although the tenant table of the same name has more.
 */
class Totem extends Model
{
}
