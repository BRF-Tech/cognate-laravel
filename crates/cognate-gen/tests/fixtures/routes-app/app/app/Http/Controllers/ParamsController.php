<?php

namespace App\Http\Controllers;

/** Handlers whose parameters PHP passes by position, not by name (outside the route-methods table). */
class ParamsController
{
    public function swap(string $b, string $a): string
    {
        return 'a='.$a.' b='.$b;
    }

    public function host(string $id): string
    {
        return 'id='.$id;
    }
}
