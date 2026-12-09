<?php

namespace App\Http\Controllers;

use App\Models\Safe;

/** Encrypted casts on PostgreSQL text and jsonb columns, read, written and serialized. */
class SafeController
{
    public function readLabel(int $id)
    {
        return ['v' => Safe::findOrFail($id)->label];
    }

    public function createLabel()
    {
        $safe = Safe::create(['label' => 'a label']);

        return ['id' => $safe->id];
    }

    public function readSecret(int $id)
    {
        return ['v' => Safe::findOrFail($id)->secret];
    }

    public function createSecret()
    {
        $safe = Safe::create(['label' => 'made', 'secret' => 'a secret']);

        return ['id' => $safe->id];
    }

    public function readVault(int $id)
    {
        return ['v' => Safe::findOrFail($id)->vault];
    }

    public function createVault()
    {
        $safe = Safe::create(['label' => 'made', 'vault' => ['a' => 1]]);

        return ['id' => $safe->id];
    }

    public function readBag(int $id)
    {
        return ['v' => Safe::findOrFail($id)->bag];
    }

    public function createBag()
    {
        $safe = Safe::create(['label' => 'made', 'bag' => ['a' => 1]]);

        return ['id' => $safe->id];
    }

    public function readDoc(int $id)
    {
        return ['v' => Safe::findOrFail($id)->doc];
    }

    public function createDoc()
    {
        $safe = Safe::create(['label' => 'made', 'doc' => 'a secret']);

        return ['id' => $safe->id];
    }

    public function readToken(int $id)
    {
        return ['v' => Safe::findOrFail($id)->token];
    }

    public function createToken()
    {
        $safe = Safe::create(['label' => 'made', 'token' => 'a secret']);

        return ['id' => $safe->id];
    }

    public function readStash(int $id)
    {
        return ['v' => Safe::findOrFail($id)->stash];
    }

    public function createStash()
    {
        $safe = Safe::create(['label' => 'made', 'stash' => ['a' => 1]]);

        return ['id' => $safe->id];
    }

    public function show(int $id)
    {
        return Safe::findOrFail($id);
    }

    /** The encrypted column by `get()`: PHP's JSON shows its decrypted value. */
    public function secrets()
    {
        return Safe::query()->orderBy('id')->get(['id', 'secret']);
    }
}
