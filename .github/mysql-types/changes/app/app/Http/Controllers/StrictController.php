<?php

declare(strict_types=1);

namespace App\Http\Controllers;

use App\Models\Lantern;
use App\Services\Claims;
use Illuminate\Http\Request;

// A number given to a `string` parameter is a TypeError here.
class StrictController extends Controller
{
    public function __construct(private readonly Claims $claims) {}

    public function given(Request $request)
    {
        $sent = $this->claims->read((string) $request->input('sent'));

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
