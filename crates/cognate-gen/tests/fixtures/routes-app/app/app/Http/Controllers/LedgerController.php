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
        $none = null;

        return view('ledger.show', compact('page', 'title', 'rows', 'none'));
    }

    public function barge(Barge $barge)
    {
        return view('ledger.barge', compact('barge'));
    }

    public function form()
    {
        return view('ledger.form', ['kinds' => ['in', 'out']]);
    }

    public function store(Request $request)
    {
        $request->validate([
            'name' => 'required|string|max:5',
            'kind' => 'required|in:in,out',
        ]);

        return redirect('/ledger-form');
    }
}
