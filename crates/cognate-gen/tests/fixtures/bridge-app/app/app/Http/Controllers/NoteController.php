<?php

namespace App\Http\Controllers;

use Illuminate\Http\Request;

/** Forms whose refusals go back to their page with the messages in the session. */
class NoteController extends Controller
{
    public function form()
    {
        return ['form' => 'note'];
    }

    public function store(Request $request)
    {
        $data = $request->validate(['title' => 'required|max:5']);

        return ['title' => $data['title']];
    }

    public function stages(Request $request)
    {
        $first = $request->validate(['title' => 'required']);
        $second = $request->validate(['body' => 'required']);

        return ['title' => $first['title'], 'body' => $second['body']];
    }

    public function list()
    {
        return ['notes' => 'none'];
    }
}
