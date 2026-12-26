<?php

namespace App\Http\Controllers;

use App\Models\Lantern;
use Illuminate\Http\Request;

// PHP makes text of a number or a bool it gives to a `string` parameter.
class LooseController extends Controller
{
    public function given(Request $request)
    {
        $sent = json_decode((string) $request->input('sent'), true);

        return response()->json(['named' => $this->named($sent['name'] ?? null), 'text' => $this->text($sent['name'] ?? 'none')]);
    }

    private function named(?string $name): int
    {
        return Lantern::where('name', $name)->count();
    }

    private function text(string $name): string
    {
        return $name;
    }
}
