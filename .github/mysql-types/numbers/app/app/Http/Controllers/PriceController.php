<?php

namespace App\Http\Controllers;

use App\Models\Price;
use Illuminate\Http\Request;

class PriceController extends Controller
{
    public function index()
    {
        return Price::all();
    }

    public function show(Price $price)
    {
        return response()->json($price);
    }

    public function store(Request $request)
    {
        $data = $request->validate(['name' => 'required|string', 'raw' => 'nullable|numeric', 'fixed' => 'sometimes|numeric']);
        $price = Price::create($data);

        return response()->json($price, 201);
    }

    public function update(Request $request, Price $price)
    {
        $data = $request->validate(['name' => 'required|string', 'raw' => 'nullable|numeric', 'fixed' => 'sometimes|numeric']);
        $price->update($data);

        return response()->json($price);
    }

    public function name(Request $request, Price $price)
    {
        $data = $request->validate(['name' => 'required|string']);
        $price->update($data);

        return response()->json($price);
    }
}
