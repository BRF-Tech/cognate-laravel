<?php

namespace App\Http\Controllers;

use App\Models\Item;
use App\Models\Shop;
use App\Models\Wrong;
use Illuminate\Http\Request;

class ShopController extends Controller
{
    public function index()
    {
        return Shop::all();
    }

    public function show(Shop $shop)
    {
        return response()->json($shop);
    }

    public function store(Request $request)
    {
        $data = $request->validate(['id' => 'sometimes|string|max:255', 'name' => 'required|string', 'code' => 'nullable|string', 'type' => 'nullable|string']);
        $shop = Shop::create($data);

        return response()->json($shop, 201);
    }

    public function update(Request $request, Shop $shop)
    {
        $data = $request->validate(['id' => 'sometimes|string|max:255', 'name' => 'required|string', 'code' => 'nullable|string', 'type' => 'nullable|string']);
        $shop->update($data);

        return response()->json($shop);
    }

    public function make(Request $request)
    {
        $data = $request->validate(['id' => 'required|string|max:300', 'name' => 'required|string']);
        $shop = Shop::create($data);

        return response()->json($shop, 201);
    }

    public function destroy(Shop $shop)
    {
        $shop->delete();

        return response()->noContent();
    }

    public function full()
    {
        return Shop::with('items')->get();
    }

    public function owned()
    {
        return Item::with('shop')->get();
    }

    public function counted()
    {
        return Shop::withCount('items')->get();
    }

    public function loaded(Shop $shop)
    {
        return response()->json($shop->load('items'));
    }

    public function owner(Item $item)
    {
        return response()->json(['name' => $item->shop?->name]);
    }

    public function wrong()
    {
        return Wrong::all();
    }
}
