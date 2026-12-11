<?php

namespace App\Http\Controllers;

/** A handler behind a middleware that carries an attribute of the app's own (`StampAudit`). */
class GauntletController
{
    public function show(int $id)
    {
        return ['v' => $id];
    }
}
