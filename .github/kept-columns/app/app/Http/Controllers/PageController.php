<?php

namespace App\Http\Controllers;

use App\Models\Lantern;
use App\Models\Tag;

// Pages that read through a null: a related row that isn't there or is deleted, an empty time, a
// model that wasn't found. PHP fails where the read isn't guarded.
class PageController extends Controller
{
    public function name(Tag $tag)
    {
        return view('pages.name', ['tag' => $tag]);
    }

    public function held(Tag $tag)
    {
        return view('pages.held', ['tag' => $tag]);
    }

    public function text(Tag $tag)
    {
        return view('pages.text', ['tag' => $tag]);
    }

    public function begun(Tag $tag)
    {
        return view('pages.begun', ['tag' => $tag]);
    }

    public function asked(Tag $tag)
    {
        return view('pages.asked', ['tag' => $tag]);
    }

    public function chosen(Tag $tag)
    {
        return view('pages.chosen', ['tag' => $tag]);
    }

    public function guarded(Tag $tag)
    {
        return view('pages.guarded', ['tag' => $tag]);
    }

    public function key(Tag $tag)
    {
        return view('pages.key', ['tag' => $tag]);
    }

    public function keyOr(Tag $tag)
    {
        return view('pages.keyOr', ['tag' => $tag]);
    }

    public function optional(Tag $tag)
    {
        return view('pages.optional', ['tag' => $tag]);
    }

    public function safe(Tag $tag)
    {
        return view('pages.safe', ['tag' => $tag]);
    }

    public function either(Tag $tag)
    {
        return view('pages.either', ['tag' => $tag]);
    }

    public function known(Tag $tag)
    {
        return view('pages.known', ['tag' => $tag]);
    }

    public function block(Tag $tag)
    {
        return view('pages.block', ['tag' => $tag]);
    }

    public function bare(Tag $tag)
    {
        return view('pages.bare', ['tag' => $tag]);
    }

    public function bareBlock(Tag $tag)
    {
        return view('pages.bareBlock', ['tag' => $tag]);
    }

    public function since(Tag $tag)
    {
        return view('pages.since', ['tag' => $tag]);
    }

    public function sinceCut(Tag $tag)
    {
        return view('pages.sinceCut', ['tag' => $tag]);
    }

    public function deepOr(Tag $tag)
    {
        return view('pages.deepOr', ['tag' => $tag]);
    }

    public function sinceSafe(Tag $tag)
    {
        return view('pages.sinceSafe', ['tag' => $tag]);
    }

    public function lit(Lantern $lantern)
    {
        return view('pages.lit', ['lantern' => $lantern]);
    }

    public function litIso(Lantern $lantern)
    {
        return view('pages.litIso', ['lantern' => $lantern]);
    }

    public function litIsoSafe(Lantern $lantern)
    {
        return view('pages.litIsoSafe', ['lantern' => $lantern]);
    }

    public function litSafe(Lantern $lantern)
    {
        return view('pages.litSafe', ['lantern' => $lantern]);
    }

    public function each()
    {
        return view('pages.each', ['tags' => Tag::orderBy('id')->get()]);
    }

    public function eachSafe()
    {
        return view('pages.eachSafe', ['tags' => Tag::orderBy('id')->get()]);
    }

    public function eachShelf()
    {
        return view('pages.eachShelf', ['tags' => Tag::orderBy('id')->get()]);
    }

    public function first(string $name)
    {
        return view('pages.first', ['lantern' => Lantern::where('name', $name)->first()]);
    }

    public function firstSafe(string $name)
    {
        return view('pages.firstSafe', ['lantern' => Lantern::where('name', $name)->first()]);
    }

    public function firstAsked(string $name)
    {
        return view('pages.firstAsked', ['lantern' => Lantern::where('name', $name)->first()]);
    }

    // The same read in a method, not in a view.
    public function read(Tag $tag)
    {
        return response()->json(['name' => $tag->lantern->name]);
    }

    public function readTime(Lantern $lantern)
    {
        return response()->json(['year' => $lantern->lit_at->format('Y')]);
    }

    public function readIso(Lantern $lantern)
    {
        return response()->json(['at' => $lantern->lit_at->toIso8601String()]);
    }
}
