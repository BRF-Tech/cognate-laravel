<?php

declare(strict_types=1);

namespace App\Http\Controllers;

use App\Models\Mooring;
use App\Services\Claims;
use Illuminate\Http\Request;

// A number given to a `string` parameter is a TypeError here.
class StrictController extends Controller
{
    public function __construct(private readonly Claims $claims) {}

    public function carried(Request $request)
    {
        $claims = $this->claims->read((string) $request->input('token'));

        return response()->json($this->named($claims['t'] ?? null));
    }

    private function named(?string $name): int
    {
        return Mooring::where('name', $name)->count();
    }
}
