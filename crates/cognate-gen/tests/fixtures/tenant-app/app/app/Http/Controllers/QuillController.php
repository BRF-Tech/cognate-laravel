<?php

namespace App\Http\Controllers;

use App\Models\Quill;

/** A model whose app trait declares an accessor on `handle`: the model as JSON, a read and a write of `handle`. */
class QuillController
{
    public function show(int $id)
    {
        return Quill::findOrFail($id);
    }

    public function handle(int $id)
    {
        return ['v' => Quill::findOrFail($id)->handle];
    }

    public function storeHandle()
    {
        $quill = Quill::create(['handle' => 'quiet']);

        return ['id' => $quill->id];
    }
}
