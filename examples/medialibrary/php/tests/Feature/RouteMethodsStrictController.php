<?php

declare(strict_types=1);

namespace Tests\Feature;

use Illuminate\Routing\Controller;

/**
 * An `int` parameter's handler in a file with strict types, for RouteMethodsTest: strict types
 * apply to the calls a file makes, and Laravel calls the action from its own file. The routes-app
 * fixture's StrictController has the same method.
 */
class RouteMethodsStrictController extends Controller
{
    public function show(int $strict): string
    {
        return 'route GET|HEAD route-methods/stricts/{strict} strict='.$strict;
    }
}
