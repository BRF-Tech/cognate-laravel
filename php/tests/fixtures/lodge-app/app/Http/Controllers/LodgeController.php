<?php

namespace App\Http\Controllers;

use Illuminate\Http\Request;
use Illuminate\Support\Facades\Auth;

class LodgeController extends Controller
{
    public function hall()
    {
        return view('hall');
    }

    public function back()
    {
        return back();
    }

    public function resume()
    {
        return redirect()->intended('/desk');
    }

    public function desk(Request $request)
    {
        return view('desk', ['name' => $request->user()->name, 'number' => Auth::id()]);
    }

    public function me(Request $request)
    {
        return ['id' => Auth::id(), 'name' => $request->user()->name, 'in' => Auth::check()];
    }

    public function verify()
    {
        return view('verify');
    }

    public function keys(Request $request)
    {
        return view('keys', ['name' => $request->user()->name]);
    }
}
