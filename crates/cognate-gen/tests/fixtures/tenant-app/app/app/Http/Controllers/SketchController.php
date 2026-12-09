<?php

namespace App\Http\Controllers;

use App\Models\Sketch;

/** A JSON column whose cast only the model's own `$casts` declares: a read of `layers`, the model as JSON, and create() with an array value. */
class SketchController
{
    public function layers(int $id)
    {
        return ['layers' => Sketch::findOrFail($id)->layers];
    }

    public function show(int $id)
    {
        return Sketch::findOrFail($id);
    }

    public function store()
    {
        $sketch = Sketch::create(['title' => 'made', 'layers' => ['grid' => true, 'marks' => [1, 2]]]);

        return ['id' => $sketch->id];
    }
}
