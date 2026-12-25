<?php

namespace App\Http\Controllers;

use App\Models\Locket;
use Illuminate\Http\Request;

/** A null where a response's body goes, and a column's cast where pluck() and toArray() read it. */
class LocketController
{
    public function none()
    {
        $locket = Locket::where('name', 'nobody')->first();

        return response()->json($locket);
    }

    public function bare()
    {
        return response()->json(null);
    }

    public function gone()
    {
        return response()->json(null, 404);
    }

    public function emptied()
    {
        return response()->json(null, 204);
    }

    public function column()
    {
        $locket = Locket::findOrFail(2);

        return response()->json($locket->extra);
    }

    public function filled()
    {
        $locket = Locket::findOrFail(1);

        return response()->json($locket->extra);
    }

    public function name()
    {
        $locket = Locket::where('name', 'nobody')->first();

        return response()->json($locket?->name);
    }

    public function wrapped()
    {
        $locket = Locket::where('name', 'nobody')->first();

        return response()->json(['locket' => $locket]);
    }

    public function listed()
    {
        $locket = Locket::where('name', 'nobody')->first();

        return response()->json([$locket]);
    }

    public function nothing()
    {
        return null;
    }

    public function missing()
    {
        return Locket::where('name', 'nobody')->first();
    }

    public function held()
    {
        return Locket::where('name', 'gold')->first();
    }

    public function returnedColumn()
    {
        $locket = Locket::findOrFail(2);

        return $locket->extra;
    }

    public function returnedNotes()
    {
        $locket = Locket::findOrFail(1);

        return $locket->notes;
    }

    public function returnedText()
    {
        $locket = Locket::findOrFail(3);

        return $locket->notes;
    }

    public function returnedFalse()
    {
        $locket = Locket::findOrFail(4);

        return $locket->notes;
    }

    public function answerNull()
    {
        return response(null, 404);
    }

    public function answerNone()
    {
        return response(null, 204);
    }

    public function answerMissing()
    {
        $locket = Locket::where('name', 'nobody')->first();

        return response($locket, 202);
    }

    public function answerHeld()
    {
        $locket = Locket::where('name', 'gold')->first();

        return response($locket, 202);
    }

    public function answerColumn()
    {
        $locket = Locket::findOrFail(2);

        return response($locket->extra, 202);
    }

    public function answerNotes()
    {
        $locket = Locket::findOrFail(1);

        return response($locket->notes, 202);
    }

    public function answerNumber()
    {
        return response(5, 202);
    }

    public function answerTrue()
    {
        return response(true);
    }

    public function answerFalse()
    {
        return response(false, 202);
    }

    public function answerList()
    {
        return response(['a' => null], 202);
    }

    public function pluckNotes()
    {
        return response()->json(Locket::orderBy('id')->pluck('notes'));
    }

    public function pluckExtra()
    {
        return response()->json(Locket::orderBy('id')->pluck('extra'));
    }

    public function pluckState()
    {
        return response()->json(Locket::orderBy('id')->pluck('state'));
    }

    public function pluckWas()
    {
        return response()->json(Locket::orderBy('id')->pluck('was'));
    }

    public function pluckOpened()
    {
        return response()->json(Locket::orderBy('id')->pluck('opened_at'));
    }

    public function pluckClosed()
    {
        return response()->json(Locket::orderBy('id')->pluck('closed_at'));
    }

    public function pluckCreated()
    {
        return response()->json(Locket::orderBy('id')->pluck('created_at'));
    }

    public function pluckName()
    {
        return response()->json(Locket::orderBy('id')->pluck('name'));
    }

    public function all()
    {
        return response()->json(Locket::orderBy('id')->get());
    }

    public function some()
    {
        return response()->json(Locket::orderBy('id')->get(['id', 'notes', 'was']));
    }

    public function names()
    {
        return response()->json(Locket::orderBy('id')->get(['id', 'name']));
    }

    public function one()
    {
        $locket = Locket::findOrFail(1);

        return response()->json(['name' => $locket->name, 'closed' => $locket->closed_at]);
    }

    public function found(Request $request)
    {
        return response()->json(Locket::findOrFail($request->input('id')));
    }
}
