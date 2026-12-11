<?php

namespace App\Http\Controllers;

use App\Models\Couter;

/** `Couter`, which leaves out the timestamps Eloquent stamps: each kind of write, and reads. */
class CouterController
{
    public function label(int $id)
    {
        return Couter::findOrFail($id)->label;
    }

    public function store()
    {
        $c = Couter::create(['label' => 'plain']);
        return $c->id;
    }

    public function rename(int $id)
    {
        $c = Couter::findOrFail($id);
        $c->update(['label' => 'plain']);
        return $c->id;
    }

    public function save(int $id)
    {
        $c = Couter::findOrFail($id);
        $c->label = 'plain';
        $c->save();
        return $c->id;
    }

    public function quietly(int $id)
    {
        $c = Couter::findOrFail($id);
        $c->forceFill(['label' => 'plain'])->saveQuietly();
        return $c->id;
    }

    public function raise(int $id)
    {
        $c = Couter::findOrFail($id);
        $c->increment('level');
        return $c->id;
    }

    public function bulk()
    {
        return Couter::where('label', 'plain')->update(['label' => 'worn']);
    }

    public function keep()
    {
        $c = Couter::firstOrCreate(['label' => 'plain']);
        return $c->id;
    }

    public function merge()
    {
        $c = Couter::updateOrCreate(['label' => 'plain'], ['level' => 2]);
        return $c->id;
    }

    public function draft()
    {
        $c = Couter::firstOrNew(['label' => 'plain']);
        $c->save();
        return $c->id;
    }

    public function stamp(int $id)
    {
        $c = Couter::findOrFail($id);
        return $c->getAttribute('created_at');
    }

    public function stampLabel(int $id)
    {
        $c = Couter::findOrFail($id);
        return $c->getAttribute('label');
    }
}
