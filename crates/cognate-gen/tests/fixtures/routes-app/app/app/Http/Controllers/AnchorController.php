<?php

namespace App\Http\Controllers;

class AnchorController
{
    public function show(string $anchor): string
    {
        return 'route GET|HEAD route-methods/anchors/{anchor} anchor='.$anchor;
    }

    public function word(string $word): string
    {
        return 'route GET|HEAD route-methods/anchors/{word} word='.$word;
    }
}
