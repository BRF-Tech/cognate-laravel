<?php

namespace App\Http\Controllers;

use App\Models\Tag;

// Rows whose required foreign key names a row that isn't there, or that PHP doesn't show.
class TagController extends Controller
{
    public function withLantern()
    {
        return Tag::with('lantern')->orderBy('id')->get();
    }

    public function loadLantern(Tag $tag)
    {
        return response()->json($tag->load('lantern'));
    }

    public function lantern(Tag $tag)
    {
        return response()->json(['name' => $tag->lantern?->name]);
    }

    public function withKeeper()
    {
        return Tag::with('keeper')->orderBy('id')->get();
    }

    public function loadKeeper(Tag $tag)
    {
        return response()->json($tag->load('keeper'));
    }

    public function keeper(Tag $tag)
    {
        return response()->json(['name' => $tag->keeper?->name]);
    }

    public function withCrate()
    {
        return Tag::with('crate')->orderBy('id')->get();
    }

    public function loadCrate(Tag $tag)
    {
        return response()->json($tag->load('crate'));
    }

    public function crate(Tag $tag)
    {
        return response()->json(['name' => $tag->crate?->name]);
    }

    public function withMatch()
    {
        return Tag::with('match')->orderBy('id')->get();
    }

    public function loadMatch(Tag $tag)
    {
        return response()->json($tag->load('match'));
    }

    public function match(Tag $tag)
    {
        return response()->json(['name' => $tag->match?->name]);
    }

    public function withParent()
    {
        return Tag::with('parentID')->orderBy('id')->get();
    }

    public function loadParent(Tag $tag)
    {
        return response()->json($tag->load('parentID'));
    }

    public function parent(Tag $tag)
    {
        return response()->json(['name' => $tag->parentID?->name]);
    }

    public function withHolder()
    {
        return Tag::with('holder')->orderBy('id')->get();
    }

    public function loadHolder(Tag $tag)
    {
        return response()->json($tag->load('holder'));
    }

    public function holder(Tag $tag)
    {
        return response()->json(['name' => $tag->holder?->name]);
    }

    public function withShelf()
    {
        return Tag::with('shelf')->orderBy('id')->get();
    }

    public function loadShelf(Tag $tag)
    {
        return response()->json($tag->load('shelf'));
    }

    public function shelf(Tag $tag)
    {
        return response()->json(['name' => $tag->shelf?->name]);
    }
}
