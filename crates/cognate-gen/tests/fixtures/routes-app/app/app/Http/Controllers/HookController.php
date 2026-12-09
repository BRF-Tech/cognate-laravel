<?php

namespace App\Http\Controllers;

class HookController
{
    public function tie(string $hook): string
    {
        return 'route GET|HEAD route-methods/hooks/{hook}/tie hook='.$hook;
    }

    public function knot(string $hook, string $knot): string
    {
        return 'route GET|HEAD route-methods/hooks/{hook}/{knot} hook='.$hook.' knot='.$knot;
    }
}
