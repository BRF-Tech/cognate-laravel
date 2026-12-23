<?php

namespace App\Http\Controllers;

use App\Models\Barge;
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

        return $barge;
    }

    public function when(Barge $barge)
    {
        $barge->load(['anchors' => fn ($q) => $q->where('id', '>', 1)->latest('id')]);

        return response()->json(['barge' => $barge, 'count' => $barge->anchors->count()]);
    }
}
