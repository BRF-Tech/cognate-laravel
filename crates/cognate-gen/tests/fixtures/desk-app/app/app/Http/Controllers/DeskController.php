<?php

namespace App\Http\Controllers;

use Illuminate\Http\Request;
use Illuminate\Support\Facades\Auth;
use Illuminate\Support\Facades\Session;

/**
 * A help desk: a lead agent covers for another agent's queue (keys in the PHP session, which
 * the agents' own panel reads) and hands it back.
 */
class DeskController extends Controller
{
    private const SHIFT_KEY = 'desk.shift';

    public function cover(Request $request, string $agent)
    {
        abort_unless(Auth::guard('agent')->check(), 403);

        $request->session()->put('covering_for', $agent);
        $request->session()->put(self::SHIFT_KEY, ['desk' => 3, 'queue' => 'billing']);
        $request->session()->regenerate();

        return redirect('/desk');
    }

    public function handBack(Request $request)
    {
        if (Auth::guard('agent')->check()) {
            $request->session()->forget(['covering_for', self::SHIFT_KEY]);
            Session::forget('desk_'.sha1(self::class));

            if (tenancy()->initialized) {
                tenancy()->end();
            }
        }

        return redirect('/desk');
    }

    public function pin(Request $request)
    {
        session(['pinned_'.$request->query('pane', 'a') => true]);

        return response()->json(['pinned' => true]);
    }
}
