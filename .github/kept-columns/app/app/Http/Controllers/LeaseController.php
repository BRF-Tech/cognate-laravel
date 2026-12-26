<?php

namespace App\Http\Controllers;

use App\Models\Lease;
use Illuminate\Http\Request;

class LeaseController extends Controller
{
    public function index()
    {
        return Lease::orderBy('id')->get();
    }

    public function update(Request $request, Lease $lease)
    {
        $lease->update($request->validate(['name' => 'required|string', 'until' => 'nullable|date']));

        return response()->json($lease);
    }
}
