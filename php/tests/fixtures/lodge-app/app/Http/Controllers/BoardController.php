<?php

namespace App\Http\Controllers;

use Illuminate\Http\Request;

class BoardController extends Controller
{
    public function show()
    {
        return view('board');
    }

    public function pin(Request $request)
    {
        $data = $request->validate(['title' => ['required', 'string', 'max:20']]);

        return redirect('/board')->with('status', $data['title']);
    }

    public function full()
    {
        return redirect('/board')->withErrors(['title' => 'The board is full.'])->withInput();
    }

    public function turn()
    {
        return back()->with('status', 'Turned over');
    }
}
