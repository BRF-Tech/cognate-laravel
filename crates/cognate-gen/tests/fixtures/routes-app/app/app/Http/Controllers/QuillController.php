<?php

namespace App\Http\Controllers;

class QuillController
{
    public function store(): string
    {
        return 'route POST route-methods/quills/new';
    }

    public function show(string $quill): string
    {
        return 'route GET|HEAD route-methods/quills/{quill} quill='.$quill;
    }
}
