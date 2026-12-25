<?php

namespace App\Http\Controllers;

use App\Models\Barge;

/** Pages whose views call methods of the model they get. */
class SailController
{
    public function card(Barge $barge)
    {
        return view('sails.card', ['barge' => $barge]);
    }

    public function sides(Barge $barge)
    {
        return view('sails.sides', ['barge' => $barge]);
    }

    public function crew(Barge $barge)
    {
        return view('sails.crew', ['barge' => $barge]);
    }

    public function dates(Barge $barge)
    {
        return view('sails.dates', ['barge' => $barge]);
    }

    public function branch(Barge $barge)
    {
        return view('sails.branch', ['barge' => $barge]);
    }

    public function flag(Barge $barge)
    {
        return view('sails.flag', ['barge' => $barge]);
    }

    public function bow(Barge $barge)
    {
        return view('sails.bow', ['barge' => $barge]);
    }

    public function dock(Barge $barge)
    {
        return view('dock::'.$barge->berth(), ['barge' => $barge, 'side' => 'port']);
    }

    // The rest stop: what they print isn't what the generated app would.
    public function moment(Barge $barge)
    {
        return view('sails.moment', ['barge' => $barge]);
    }

    public function listed(Barge $barge)
    {
        return view('sails.listed', ['barge' => $barge]);
    }

    public function drawn(Barge $barge)
    {
        return view('sails.drawn', ['barge' => $barge]);
    }

    public function first(Barge $barge)
    {
        return view('sails.first', ['barge' => $barge]);
    }

    public function whole(Barge $barge)
    {
        return view('sails.whole', ['barge' => $barge]);
    }
}
