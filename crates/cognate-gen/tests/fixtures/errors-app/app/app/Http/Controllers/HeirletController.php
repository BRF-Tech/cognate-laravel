<?php

namespace App\Http\Controllers;

use App\Models\Heirlet;

/**
 * The writes of a model whose casts come from a trait (`Heirlet`). A value given as PHP's value
 * (`$row['hnote']`) into a cast column, the raw attributes the `created` observer logs, the change
 * check of `save()`, and a query's `update()`: each follows the cast model:show reported, or
 * answers 501 naming it.
 */
class HeirletController
{
    public function keepNote()
    {
        $row = ['hnote' => 'a note'];
        $heirlet = Heirlet::query()->firstOrCreate(['code' => 'n1'], ['hnote' => $row['hnote']]);

        return ['id' => $heirlet->id];
    }

    public function keepPin()
    {
        $row = ['hpin' => 'a pin'];
        $heirlet = Heirlet::query()->firstOrCreate(['code' => 'p1'], ['hpin' => $row['hpin']]);

        return ['id' => $heirlet->id];
    }

    public function keepList()
    {
        $row = ['hlist' => ['a', 'b']];
        $heirlet = Heirlet::query()->firstOrCreate(['code' => 'l1'], ['hlist' => $row['hlist']]);

        return ['id' => $heirlet->id];
    }

    public function keepAt()
    {
        $row = ['hat' => '2026-01-02 03:04:05'];
        $heirlet = Heirlet::query()->firstOrCreate(['code' => 'a1'], ['hat' => $row['hat']]);

        return ['id' => $heirlet->id];
    }

    public function freshNote()
    {
        $row = ['hnote' => 'a note'];
        $heirlet = Heirlet::query()->firstOrNew(['code' => 'f1'], ['hnote' => $row['hnote']]);
        $heirlet->save();

        return ['id' => $heirlet->id];
    }

    public function freshPin()
    {
        $row = ['hpin' => 'a pin'];
        $heirlet = Heirlet::query()->firstOrNew(['code' => 'f2'], ['hpin' => $row['hpin']]);
        $heirlet->save();

        return ['id' => $heirlet->id];
    }

    public function freshList()
    {
        $row = ['hlist' => ['a', 'b']];
        $heirlet = Heirlet::query()->firstOrNew(['code' => 'f3'], ['hlist' => $row['hlist']]);
        $heirlet->save();

        return ['id' => $heirlet->id];
    }

    public function createNote()
    {
        $heirlet = Heirlet::create(['code' => 'c1', 'hnote' => 'a note']);

        return ['id' => $heirlet->id];
    }

    public function createAt()
    {
        $heirlet = Heirlet::create(['code' => 'c2', 'hat' => '2026-01-02 03:04:05']);

        return ['id' => $heirlet->id];
    }

    public function createList()
    {
        $heirlet = Heirlet::create(['code' => 'c3', 'hlist' => ['a', 'b']]);

        return ['id' => $heirlet->id];
    }

    public function saveNote(Heirlet $heirlet)
    {
        $heirlet->hnote = 'a note';
        $heirlet->save();

        return ['id' => $heirlet->id];
    }

    public function savePin(Heirlet $heirlet)
    {
        $heirlet->hpin = 'a pin';
        $heirlet->save();

        return ['id' => $heirlet->id];
    }

    public function savePinSame(Heirlet $heirlet)
    {
        $heirlet->hpin = $heirlet->hpin;
        $heirlet->save();

        return ['id' => $heirlet->id];
    }

    /** The plain text the row's hash came from (`keepPin`, `freshPin`), set again: a new hash. */
    public function savePinSamePlain(Heirlet $heirlet)
    {
        $heirlet->hpin = 'a pin';
        $heirlet->save();

        return ['id' => $heirlet->id];
    }

    public function saveNoteSame(Heirlet $heirlet)
    {
        $heirlet->hnote = $heirlet->hnote;
        $heirlet->save();

        return ['id' => $heirlet->id];
    }

    public function queryNote(int $id)
    {
        $n = Heirlet::query()->where('id', $id)->update(['hnote' => 'a note']);

        return ['n' => $n];
    }

    public function queryAt(int $id)
    {
        $n = Heirlet::query()->where('id', $id)->update(['hat' => '2026-01-02 03:04:05']);

        return ['n' => $n];
    }
}
