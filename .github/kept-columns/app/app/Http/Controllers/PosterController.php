<?php

namespace App\Http\Controllers;

use App\Models\Badge;
use App\Models\CastPoster;
use App\Models\Poster;
use App\Models\ShownPoster;
use App\Models\TraitPoster;
use App\Rules\In;
use App\Rules\Password;
use Illuminate\Http\Request;
use Illuminate\Validation\Rule;

class PosterController extends Controller
{
    public function byKey(Request $request, Poster $poster)
    {
        $request->validate(['slug' => ['required', 'string', Rule::unique('posters', 'slug')->ignore($poster)]]);

        return response()->noContent();
    }

    public function byKeyNamed(Request $request, Poster $poster)
    {
        $request->validate(['slug' => ['required', 'string', Rule::unique('posters', 'slug')->ignore($poster, 'id')]]);

        return response()->noContent();
    }

    public function byCode(Request $request, Poster $poster)
    {
        $request->validate(['slug' => ['required', 'string', Rule::unique('posters', 'slug')->ignore($poster, 'code')]]);

        return response()->noContent();
    }

    public function byValue(Request $request, Poster $poster)
    {
        $request->validate(['slug' => ['required', 'string', Rule::unique('posters', 'slug')->ignore($poster->code, 'code')]]);

        return response()->noContent();
    }

    public function badge(Request $request, Badge $badge)
    {
        $request->validate(['slug' => ['required', 'string', Rule::unique('badges', 'slug')->ignore($badge)]]);

        return response()->noContent();
    }

    public function word(Request $request)
    {
        $request->validate(['word' => ['string', new Password]]);

        return response()->noContent();
    }

    public function listed(Request $request)
    {
        $request->validate(['word' => ['string', new In]]);

        return response()->noContent();
    }

    public function chosen(Request $request)
    {
        $request->validate(['word' => ['string', Rule::in(['a', 'b', 1 => 'c'])]]);

        return response()->noContent();
    }

    public function written(Request $request)
    {
        $request->validate(['word' => ['string', 'required', 1 => 'in:a,c']]);

        return response()->noContent();
    }

    public function shown(int $id)
    {
        return response()->json(['id' => ShownPoster::findOrFail($id)->id]);
    }

    public function cast(int $id)
    {
        return response()->json(['id' => CastPoster::findOrFail($id)->id]);
    }

    public function fromTrait(int $id)
    {
        return response()->json(['id' => TraitPoster::findOrFail($id)->id]);
    }

    public function shownRow(int $id)
    {
        return response()->json(ShownPoster::findOrFail($id));
    }

    public function active()
    {
        return response()->json(['count' => Poster::active()->count(), 'query' => Poster::query()->active()->count()]);
    }

    public function coded()
    {
        return response()->json(['count' => Poster::coded()->count()]);
    }

    public function overwritten()
    {
        return response()->json(['a', 'b', 1 => 'c']);
    }

    public function continued()
    {
        return response()->json([5 => 'a', 'b']);
    }

    public function twice()
    {
        return response()->json(['a' => 1, 'b' => 2, 'a' => 3]);
    }

    public function numbered()
    {
        return response()->json(['a', 'b', '1' => 'c', true => 'd']);
    }
}
