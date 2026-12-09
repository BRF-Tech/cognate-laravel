<?php

namespace App\Http\Controllers;

class NoteController
{
    public function show(string $note): string
    {
        return 'route GET|HEAD route-methods/notes/{note} note='.$note;
    }
}
