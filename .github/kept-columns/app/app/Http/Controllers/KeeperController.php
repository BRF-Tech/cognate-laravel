<?php

namespace App\Http\Controllers;

use App\Models\Keeper;
use Illuminate\Http\Request;

class KeeperController extends Controller
{
    // A row whose key is text, which the request may change.
    public function update(Request $request, Keeper $keeper)
    {
        $data = $request->validate(['id' => 'sometimes|string', 'name' => 'required|string']);
        $keeper->update($data);

        return response()->json($keeper);
    }

    public function name(Request $request, Keeper $keeper)
    {
        $keeper->name = $request->string('name')->toString();
        $keeper->save();

        return response()->json($keeper);
    }
}
