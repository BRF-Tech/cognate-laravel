<?php

namespace App\Http\Controllers;

use App\Models\Ledger;

/** A model whose cast set isn't provable (an app trait named `SoftDeletes`): the model as JSON, a read and a write of `closed_at`. */
class LedgerController
{
    public function show(int $id)
    {
        return Ledger::findOrFail($id);
    }

    public function closedAt(int $id)
    {
        return ['v' => Ledger::findOrFail($id)->closed_at];
    }

    public function storeClosedAt()
    {
        $ledger = Ledger::create(['closed_at' => now()]);

        return ['id' => $ledger->id];
    }
}
