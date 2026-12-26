<?php

namespace App\Http\Controllers;

use App\Models\Lantern;
use App\Models\Tag;
use App\Services\Letters;
use Illuminate\Support\Str;

// An argument with a name, or one more than the first: PHP takes it by its name, ignores it or
// throws. A target gives PHP's answer or a 501, never the answer without the argument.
class GivenController extends Controller
{
    public function __construct(private readonly Letters $letters) {}

    public function letter()
    {
        return response()->json(['value' => $this->letters->found('a')]);
    }

    public function letterMore()
    {
        return response()->json(['value' => $this->letters->foundMore('a')]);
    }

    public function letterNamed()
    {
        return response()->json(['value' => $this->letters->foundNamed('a')]);
    }

    public function random()
    {
        return response()->json(['value' => strlen(Str::random(40))]);
    }

    public function randomNamed()
    {
        return response()->json(['value' => strlen(Str::random(length: 40))]);
    }

    public function load()
    {
        $tag = Tag::findOrFail(1);
        $tag->load('lantern', 'keeper');

        return response()->json(['value' => $tag->id]);
    }

    public function loadUnknown()
    {
        $tag = Tag::findOrFail(1);
        $tag->load('lantern', 'nothing');

        return response()->json(['value' => $tag->id]);
    }

    public function loadNamed()
    {
        $tag = Tag::findOrFail(1);
        $tag->load(relation: 'lantern');

        return response()->json(['value' => $tag->id]);
    }

    public function withNamed()
    {
        return response()->json(['value' => Tag::query()->with(relation: 'lantern')->orderBy('id')->first()->id]);
    }

    public function attribute()
    {
        $tag = Tag::findOrFail(1);

        return response()->json(['value' => $tag->getAttribute('type')]);
    }

    public function attributeNamed()
    {
        $tag = Tag::findOrFail(1);

        return response()->json(['value' => $tag->getAttribute(name: 'type')]);
    }

    public function map()
    {
        return response()->json(['value' => Tag::query()->orderBy('id')->get()->map(fn (Tag $tag) => $tag->id)]);
    }

    public function mapNamed()
    {
        return response()->json(['value' => Tag::query()->orderBy('id')->get()->map(call: fn (Tag $tag) => $tag->id)]);
    }

    public function take()
    {
        return response()->json(['value' => Tag::query()->orderBy('id')->get()->take(-1)->first()->id]);
    }

    public function takeNamed()
    {
        return response()->json(['value' => Tag::query()->orderBy('id')->get()->take(limit: -1)->first()->id]);
    }

    public function takeOther()
    {
        return response()->json(['value' => Tag::query()->orderBy('id')->get()->take(count: -1)->first()->id]);
    }

    public function getNamed()
    {
        return response()->json(['value' => Tag::query()->orderBy('id')->get(fields: ['*'])->count()]);
    }

    public function nullNamed()
    {
        return response()->json(['value' => Tag::query()->where('type', 'none')->orWhereNull(field: 'type')->count()]);
    }

    public function updateNamed()
    {
        $lantern = Lantern::findOrFail(1);
        $lantern->update(values: ['active' => true]);

        return response()->json(['value' => $lantern->id]);
    }
}
