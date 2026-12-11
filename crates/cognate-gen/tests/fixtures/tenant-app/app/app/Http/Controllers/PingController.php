<?php

namespace App\Http\Controllers;

use App\Http\Requests\PingRequest;

/** A handler that takes an app form request it never calls: PHP still authorizes and validates it. */
class PingController
{
    public function show(PingRequest $request, int $id)
    {
        return ['v' => $id];
    }
}
