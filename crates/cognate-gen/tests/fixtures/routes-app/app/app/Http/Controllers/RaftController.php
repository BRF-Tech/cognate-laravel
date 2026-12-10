<?php

namespace App\Http\Controllers;

use Illuminate\Http\Request;

class RaftController
{
    public function show(Request $request, int $raft): string
    {
        $data = $request->validate(['name' => 'required|string']);

        return 'route GET|HEAD route-methods/rafts/{raft} raft='.$raft.' name='.$data['name'];
    }
}
