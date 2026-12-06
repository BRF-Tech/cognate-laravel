<?php

namespace App\Http\Controllers;

use App\Models\Observation;
use Illuminate\Http\Request;

/**
 * An observatory's night log: the web pages a visitor uses (F11). Every response of the `web`
 * group carries PHP's session cookie and XSRF-TOKEN, and every request that changes something is
 * checked against the session's CSRF token.
 */
class SkyController
{
    /** The log's page: a form with the session's token in it. */
    public function index()
    {
        return view('sky', ['count' => Observation::query()->count()]);
    }

    /** A new entry, from the form (`_token`) or a script (`X-XSRF-TOKEN`). */
    public function store(Request $request)
    {
        $target = (string) $request->input('target');
        abort_if($target === '', 422, 'A target is needed.');
        $observation = Observation::create(['target' => $target]);

        return response()->json(['logged' => $observation->target], 201);
    }

    /** The night's chart: a page whose URL the session keeps as the previous one. */
    public function chart()
    {
        return response()->json(['chart' => 'north']);
    }

    /** The observer on duty, kept in the session. */
    public function remember(Request $request, string $observer)
    {
        $request->session()->put('observer', $observer);

        return response()->json(['observer' => $observer]);
    }

    /** The observer leaves: the key goes, and the session gets a new ID and token. */
    public function leave(Request $request)
    {
        $request->session()->forget('observer');
        $request->session()->regenerate();

        return response()->json(['left' => true]);
    }

    /** What the session holds (PHP answers this one: the Rust app can't read PHP's session). */
    public function whoami(Request $request)
    {
        return response()->json([
            'observer' => $request->session()->get('observer'),
            'previous' => $request->session()->previousUrl(),
        ]);
    }

    /** A beacon that answers any method. */
    public function beacon()
    {
        return response()->json(['beacon' => 'on']);
    }

    /** A note flashed for the next request (the generator doesn't translate `->with()`: a gap). */
    public function flash(string $text)
    {
        return redirect('/')->with('status', $text);
    }

    /** A telescope's feed: no CSRF middleware on this route. */
    public function feed()
    {
        return response()->json(['feed' => 'telescope']);
    }

    /** A relay station's report: its group runs without the CSRF middleware. */
    public function relay()
    {
        return response()->json(['relay' => 'north']);
    }

    /** A mirror of the night's log, on a URI the code computes, without the CSRF middleware. */
    public function mirror()
    {
        return response()->json(['mirror' => true]);
    }

    /** A partner's callback, under a path the CSRF middleware lets through. */
    public function hook(string $source)
    {
        return response()->json(['received' => $source]);
    }
}
