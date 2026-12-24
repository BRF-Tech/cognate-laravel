<?php

namespace App\Http\Controllers;

use App\Models\Badge;
use App\Models\Barge;
use App\Models\Crew;
use Illuminate\Http\Request;

class LedgerController
{
    public function show(int $page)
    {
        $title = 'Page <'.$page.'>';
        $rows = ['tin' => 3, 'oak & elm' => 0];

        return view('ledger.show', ['page' => $page, 'title' => $title, 'rows' => $rows, 'gone' => null]);
    }

    public function barge(Barge $barge)
    {
        return view('ledger.barge', compact('barge'));
    }

    public function form()
    {
        $note = "One <line>\nand \"two\"\r\n\rthree  and more";

        return view('ledger.form', ['kinds' => ['in', 'out'], 'note' => $note]);
    }

    public function store(Request $request)
    {
        $request->validate([
            'name' => 'required|string|max:5',
            'kind' => 'required|in:in,out',
        ]);

        return redirect('/ledger-form');
    }

    public function fleet()
    {
        return view('ledger.fleet', ['barges' => Barge::orderBy('id')->get()]);
    }

    public function anchors()
    {
        return view('ledger.anchors', ['anchors' => \App\Models\Anchor::with('barge')->orderBy('id')->get()]);
    }

    public function moored(Barge $barge)
    {
        return view('ledger.moored', compact('barge'));
    }

    public function assets()
    {
        return view('ledger.assets');
    }

    public function loaded(Barge $barge)
    {
        $barge->load(['anchors' => fn ($q) => $q->where('name', '!=', 'bow')->orderByDesc('id')]);

        return view('ledger.loaded', compact('barge'));
    }

    public function json(Barge $barge)
    {
        $barge->load('moorings.barge', 'anchors');
        $barge->loadMissing(['anchors' => fn ($q) => $q->where('name', 'bow')]);

        return $barge;
    }

    public function when(Barge $barge)
    {
        $barge->loadMissing(['anchors' => fn ($q) => $q->where('id', '>', 1)->latest('id')]);
        $barge->loadMissing(['anchors' => fn ($q) => $q->where('name', 'bow')]);

        return response()->json(['barge' => $barge, 'count' => $barge->anchors->count()]);
    }

    public function crews()
    {
        $crews = Crew::orderBy('id')->paginate(1)->withQueryString();

        return view('ledger.crews', compact('crews'));
    }

    public function short()
    {
        return view('ledger.short', ['crews' => Crew::orderByDesc('id')->simplePaginate(10)]);
    }

    public function aboard(Barge $barge)
    {
        return view('ledger.aboard', compact('barge'));
    }

    public function badges()
    {
        return view('ledger.badges', ['badges' => Badge::orderBy('id')->get()]);
    }

    public function givers()
    {
        return view('ledger.givers', ['badges' => Badge::orderBy('id')->get()]);
    }

    public function counted()
    {
        $barges = Barge::withCount('crews')->orderBy('id')->paginate(5);

        return view('ledger.counted', compact('barges'));
    }
}
