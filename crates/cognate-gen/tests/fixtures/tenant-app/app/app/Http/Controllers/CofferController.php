<?php

namespace App\Http\Controllers;

use App\Models\Coffer;

/** Security casts only the model's own `$casts` declares: a read and a write of each column: `encrypted`, `AsEncryptedCollection`, `hashed` and `encrypted:array`. */
class CofferController
{
    public function cipher(int $id)
    {
        return ['v' => Coffer::findOrFail($id)->cipher];
    }

    public function storeCipher()
    {
        $coffer = Coffer::create(['cipher' => 'a secret']);

        return ['id' => $coffer->id];
    }

    public function bundle(int $id)
    {
        return ['v' => Coffer::findOrFail($id)->bundle];
    }

    public function storeBundle()
    {
        $coffer = Coffer::create(['bundle' => ['a', 'b']]);

        return ['id' => $coffer->id];
    }

    public function pass(int $id)
    {
        return ['v' => Coffer::findOrFail($id)->pass];
    }

    public function storePass()
    {
        $coffer = Coffer::create(['pass' => 'a password']);

        return ['id' => $coffer->id];
    }

    public function ledger(int $id)
    {
        return ['v' => Coffer::findOrFail($id)->ledger];
    }

    public function storeLedger()
    {
        $coffer = Coffer::create(['ledger' => ['a', 'b']]);

        return ['id' => $coffer->id];
    }
}
