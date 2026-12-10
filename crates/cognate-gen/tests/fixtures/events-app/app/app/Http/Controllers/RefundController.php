<?php

namespace App\Http\Controllers;

use App\Events\RefundNoted;

/** Dispatches an event whose listener carries an attribute the generator doesn't read. */
class RefundController
{
    public function note(int $id)
    {
        RefundNoted::dispatch($id);

        return ['ok' => true];
    }
}
