<?php

declare(strict_types=1);

namespace App\Http\Controllers;

use App\Models\Shelf;
use Illuminate\Contracts\View\View;

/** A shelf's printable card, front and back: the generators' v0.12 view rules. */
class CardController
{
    public function front(string $code): View
    {
        return $this->face($code, 'cards.front');
    }

    public function back(string $code): View
    {
        return $this->face($code, 'cards.back');
    }

    public function stamped(string $code): View
    {
        $shelf = Shelf::query()->where('name', $code)->first();
        abort_if($shelf === null, 404);

        return view('cards.stamped', ['shelf' => $shelf]);
    }

    private function face(string $code, string $side): View
    {
        $shelf = Shelf::query()->where('name', $code)->first();
        abort_if($shelf === null, 404);

        $card = [
            'side' => $side,
            'title' => $shelf->name,
            'labels' => $shelf->labels,
            'ratio' => 1.5,
            'whole' => 2.0,
            'note' => "a/b <c> & 'd'",
        ];

        return view($side, ['shelf' => $shelf, 'card' => $card]);
    }
}
