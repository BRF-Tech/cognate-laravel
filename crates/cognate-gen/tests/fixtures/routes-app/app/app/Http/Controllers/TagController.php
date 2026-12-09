<?php

namespace App\Http\Controllers;

class TagController
{
    public function show(string $tag): string
    {
        return 'route GET|HEAD route-methods/tags/{tag} tag='.$tag;
    }
}
