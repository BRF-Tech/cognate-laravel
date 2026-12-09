<?php

namespace App\Http\Controllers;

class KiteController
{
    public function index(): string
    {
        return 'route GET|HEAD route-methods/kites';
    }

    public function create(): string
    {
        return 'route GET|HEAD route-methods/kites/create';
    }

    public function store(): string
    {
        return 'route POST route-methods/kites';
    }

    public function show(string $kite): string
    {
        return 'route GET|HEAD route-methods/kites/{kite} kite='.$kite;
    }

    public function edit(string $kite): string
    {
        return 'route GET|HEAD route-methods/kites/{kite}/edit kite='.$kite;
    }

    public function update(string $kite): string
    {
        return 'route PUT|PATCH route-methods/kites/{kite} kite='.$kite;
    }

    public function destroy(string $kite): string
    {
        return 'route DELETE route-methods/kites/{kite} kite='.$kite;
    }
}
