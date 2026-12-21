<?php

namespace App\Http\Controllers;

use Illuminate\Http\Request;

class SkiffController
{
    public function store(Request $request): string
    {
        $data = $request->validate(['name' => 'required|string', 'rig' => 'nullable|in:sloop,ketch', 'hull' => 'nullable|not_in:steel,iron']);

        return 'name='.$data['name'];
    }

    public function attach(Request $request): string
    {
        $data = $request->validate(['name' => 'required|string', 'doc' => 'required|file']);

        return 'name='.$data['name'];
    }
}
