<?php

namespace App\Http\Controllers;

use App\Models\Item;
use App\Models\Mooring;
use App\Models\Shop;

/** Some columns of the rows: each value is the one the whole model shows. */
class PartController extends Controller
{
    public function shopPart()
    {
        return response()->json(Shop::get(['id', 'name', 'code']));
    }

    public function shopEach()
    {
        return response()->json([
            'id' => Shop::pluck('id'),
            'name' => Shop::pluck('name'),
            'code' => Shop::pluck('code'),
        ]);
    }

    public function shopOne()
    {
        return response()->json(['id' => Shop::where('id', '!=', 'x')->value('id'), 'name' => Shop::where('id', '!=', 'x')->value('name'), 'code' => Shop::where('id', '!=', 'x')->value('code')]);
    }

    public function shopFirst()
    {
        return response()->json(Shop::orderBy('id')->first(['id', 'name', 'code']));
    }

    public function mooringPart()
    {
        return response()->json(Mooring::get(['id', 'name', 'other']));
    }

    public function mooringEach()
    {
        return response()->json([
            'id' => Mooring::pluck('id'),
            'name' => Mooring::pluck('name'),
            'other' => Mooring::pluck('other'),
        ]);
    }

    public function mooringOne()
    {
        return response()->json(['id' => Mooring::where('id', '!=', 'x')->value('id'), 'name' => Mooring::where('id', '!=', 'x')->value('name'), 'other' => Mooring::where('id', '!=', 'x')->value('other')]);
    }

    public function mooringFirst()
    {
        return response()->json(Mooring::orderBy('id')->first(['id', 'name', 'other']));
    }

    public function itemPart()
    {
        return response()->json(Item::get(['id', 'shop_id', 'label']));
    }

    public function itemEach()
    {
        return response()->json([
            'id' => Item::pluck('id'),
            'shop_id' => Item::pluck('shop_id'),
            'label' => Item::pluck('label'),
        ]);
    }

    public function itemOne()
    {
        return response()->json(['id' => Item::where('id', '!=', 'x')->value('id'), 'shop_id' => Item::where('id', '!=', 'x')->value('shop_id'), 'label' => Item::where('id', '!=', 'x')->value('label')]);
    }

    public function itemFirst()
    {
        return response()->json(Item::orderBy('id')->first(['id', 'shop_id', 'label']));
    }
}
