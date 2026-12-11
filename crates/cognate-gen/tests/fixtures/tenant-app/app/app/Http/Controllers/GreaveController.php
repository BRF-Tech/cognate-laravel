<?php

namespace App\Http\Controllers;

use App\Attributes\Audited;

/**
 * A controller one of whose handlers carries an attribute of the app's own, which a middleware of
 * the app may read: the generator doesn't, so none of the controller's handlers is translated.
 */
class GreaveController
{
    #[Audited]
    public function show(int $id)
    {
        return ['v' => $id];
    }

    public function plain(int $id)
    {
        return ['v' => $id];
    }
}
