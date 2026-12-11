<?php

namespace App\Http\Controllers;

use App\Models\Camail;

/** A model whose `$hidden` is a hooked property: the model as JSON and a read of `code`. */
class CamailController
{
    public function show(int $id)
    {
        return Camail::findOrFail($id);
    }

    public function code(int $id)
    {
        return ['v' => Camail::findOrFail($id)->code];
    }
}
