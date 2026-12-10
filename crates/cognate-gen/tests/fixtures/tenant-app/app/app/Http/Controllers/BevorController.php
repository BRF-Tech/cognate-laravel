<?php

namespace App\Http\Controllers;

use App\Models\Bevor;

/** Views of `Bevor`s, which leave out the hidden `rating`: one reads it, one doesn't. */
class BevorController
{
    public function index()
    {
        return view('bevors.index', ['bevors' => Bevor::query()->get()]);
    }

    public function labels()
    {
        return view('bevors.labels', ['bevors' => Bevor::query()->get()]);
    }
}
