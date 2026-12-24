<?php

namespace App\Http\Controllers;

use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Redirect;

class FlashController
{
    public function done(): string
    {
        return 'done';
    }

    public function named(string $who): RedirectResponse
    {
        return redirect()->route('flash.done')->with('success', 'Saved '.$who);
    }

    public function helper(): RedirectResponse
    {
        return to_route('flash.done')->with(['status' => 'saved', 'count' => 9007199254740993])->with('note', null);
    }

    public function facade(): RedirectResponse
    {
        return Redirect::route('flash.done')->with('list', ['b' => ['x', 'y/z'], 'a' => 1, 'c' => ['2' => 1.5, '1' => null, '3' => -0.0]]);
    }

    public function back(Request $request): RedirectResponse
    {
        return back()->with('success', 'Kept '.$request->input('kept'));
    }

    public function plainBack(): RedirectResponse
    {
        return redirect()->back(303);
    }

    public function intended(): RedirectResponse
    {
        return redirect()->intended('/flash/done?from=intended')->with('status', 'in');
    }

    public function input(): RedirectResponse
    {
        return back()->withInput();
    }

    public function refuse(): RedirectResponse
    {
        return back()->withErrors(['email' => 'Not known.', 'name' => ['Short.', 'Odd.', 'Short.']])->onlyInput('email', 'name');
    }

    public function message(): RedirectResponse
    {
        return redirect('/flash/done?from=message')->withErrors('Try again.');
    }

    public function store(Request $request): RedirectResponse
    {
        $data = $request->validate(['name' => 'required|string|min:3', 'email' => 'nullable|email']);

        return redirect()->route('flash.done')->with('success', $data['name']);
    }
}
