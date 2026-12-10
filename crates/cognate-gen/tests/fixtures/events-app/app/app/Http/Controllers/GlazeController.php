<?php

namespace App\Http\Controllers;

use App\Models\Corbel;
use App\Models\Finial;
use App\Models\Lintel;
use App\Models\Ormolu;
use App\Models\Plinth;
use App\Models\Quillon;
use App\Models\Tessel;

/**
 * What PHP's JSON of a model shows beyond the values its columns hold: accessors and mutators
 * on columns, `$appends`, the model's own `serializeDate()` and `toArray()`, and calls that
 * change at run time what it shows.
 */
class GlazeController
{
    /** PHP's JSON shows the value `getMottoAttribute()` computes. */
    public function quillon(int $id)
    {
        return Quillon::query()->findOrFail($id);
    }

    /** A read of the column the accessor computes. */
    public function quillonMotto(int $id)
    {
        return ['motto' => Quillon::query()->findOrFail($id)->motto];
    }

    /** A write through the `crest` mutator. */
    public function quillonCrest(int $id)
    {
        $quillon = Quillon::query()->findOrFail($id);
        $quillon->crest = 'Bold';
        $quillon->save();

        return ['ok' => true];
    }

    /** The model's column without an accessor is read as before. */
    public function quillonGloss(int $id)
    {
        return ['gloss' => Quillon::query()->findOrFail($id)->gloss];
    }

    /** PHP's JSON shows `gleam`, which `getGleamAttribute()` computes. */
    public function tessel(int $id)
    {
        return Tessel::query()->findOrFail($id);
    }

    /** PHP's JSON writes `created_at` and `updated_at` through the model's `serializeDate()`. */
    public function ormolu(int $id)
    {
        return Ormolu::query()->findOrFail($id);
    }

    /** PHP's JSON is what the model's own `toArray()` returns. */
    public function corbel(int $id)
    {
        return Corbel::query()->findOrFail($id);
    }

    /** The accessor and `$appends` come from the model's source. */
    public function finial(int $id)
    {
        return Finial::query()->findOrFail($id);
    }

    public function finialGloss(int $id)
    {
        return ['gloss' => Finial::query()->findOrFail($id)->gloss];
    }

    /** The model's `booted()` hides `gloss` on every model a query gives. */
    public function lintel(int $id)
    {
        return Lintel::query()->findOrFail($id);
    }

    /** No call changes what this JSON shows. */
    public function plinth(int $id)
    {
        return Plinth::query()->findOrFail($id);
    }

    public function plinthHidden(int $id)
    {
        $plinth = Plinth::query()->findOrFail($id);
        $plinth->makeHidden('gloss');

        return $plinth;
    }

    public function plinthVisible(int $id)
    {
        return Plinth::query()->findOrFail($id)->makeVisible('gloss');
    }

    public function plinthSetHidden(int $id)
    {
        $plinth = Plinth::query()->findOrFail($id);
        $plinth->setHidden(['gloss']);

        return $plinth;
    }

    public function plinthSetVisible(int $id)
    {
        return Plinth::query()->findOrFail($id)->setVisible(['id']);
    }

    public function plinthAppend(int $id)
    {
        return Plinth::query()->findOrFail($id)->append('shimmer');
    }

    public function plinthsHidden()
    {
        return Plinth::query()->orderBy('id')->get()->makeHidden('gloss');
    }
}
