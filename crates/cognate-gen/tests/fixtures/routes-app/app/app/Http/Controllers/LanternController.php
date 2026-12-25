<?php

namespace App\Http\Controllers;

use Illuminate\Contracts\View\View;

/** Pages that only pass on what one method of theirs gives. */
class LanternController
{
    public function dark(string $colour): View
    {
        return $this->render($colour, 'dark');
    }

    public function lit(string $colour): View
    {
        return $this->render($colour, 'lit');
    }

    private function render(string $colour, string $view): View
    {
        return view('lanterns.'.$view, ['colour' => $colour]);
    }
}
