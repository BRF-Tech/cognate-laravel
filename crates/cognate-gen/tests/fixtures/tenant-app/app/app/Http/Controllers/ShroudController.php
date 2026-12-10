<?php

namespace App\Http\Controllers;

use App\Models\Shroud;
use Illuminate\Http\Resources\Json\JsonResource;

/** A model that overrides `getHidden()`: each way PHP serializes it, and a read of `code`. */
class ShroudController
{
    public function show(int $id)
    {
        return Shroud::findOrFail($id);
    }

    public function code(int $id)
    {
        return ['v' => Shroud::findOrFail($id)->code];
    }

    public function listed()
    {
        return Shroud::all();
    }

    public function wrapped()
    {
        return ['items' => Shroud::query()->get()];
    }

    public function asArray(int $id)
    {
        return Shroud::findOrFail($id)->toArray();
    }

    public function asJson(int $id)
    {
        return Shroud::findOrFail($id)->toJson();
    }

    public function attrs(int $id)
    {
        return Shroud::findOrFail($id)->attributesToArray();
    }

    public function encoded(int $id)
    {
        return json_encode(Shroud::findOrFail($id));
    }

    public function responded(int $id)
    {
        return response()->json(Shroud::findOrFail($id));
    }

    public function paged()
    {
        return Shroud::query()->paginate(10);
    }

    public function resource(int $id)
    {
        return new JsonResource(Shroud::findOrFail($id));
    }

    public function resources()
    {
        return JsonResource::collection(Shroud::all());
    }
}
