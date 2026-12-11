<?php

namespace App\Http\Controllers;

use App\Models\Tassel;

/** `Tassel::tasselable()`, on the morph columns `Tassel` leaves out: eager-loaded and read. */
class TasselController
{
    public function owner(int $id)
    {
        return Tassel::with('tasselable')->findOrFail($id)->tasselable;
    }
}
