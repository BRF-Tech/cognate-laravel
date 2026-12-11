<?php

namespace App\Http\Controllers;

use App\Models\Shelf;

/** The dates Eloquent adds (`SoftDeletes`, timestamps): the model as JSON, reads of `deleted_at` and `created_at`, and a create that sets `created_at` and `updated_at`. */
class ShelfController
{
    public function show(int $id)
    {
        return Shelf::findOrFail($id);
    }

    public function deletedAt(int $id)
    {
        return ['v' => Shelf::findOrFail($id)->deleted_at];
    }

    public function createdAt(int $id)
    {
        return ['v' => Shelf::findOrFail($id)->created_at];
    }

    public function storeLabel()
    {
        $shelf = Shelf::create(['label' => 'made']);

        return ['id' => $shelf->id];
    }
}
