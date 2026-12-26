<?php

namespace App\Http\Controllers;

use App\Models\Lantern;
use App\Models\OwnNames;
use App\Models\OwnNamesToo;
use App\Models\SnakeNames;
use App\Models\Tag;
use App\Services\Settings;
use Illuminate\Support\Str;

// What nothing in the action says: a setting of the model, a key put together, a macro. A target
// gives PHP's answer or a 501.
class SilentController extends Controller
{
    public function __construct(private readonly Settings $settings) {}

    public function ownNames()
    {
        return OwnNames::with('heldLantern')->orderBy('id')->get();
    }

    public function ownNamesToo()
    {
        return OwnNamesToo::with('heldLantern')->orderBy('id')->get();
    }

    public function snakeNames()
    {
        return SnakeNames::with('heldLantern')->orderBy('id')->get();
    }

    public function given()
    {
        return response()->json(['value' => $this->settings->given('far.one')]);
    }

    public function givenOr()
    {
        return response()->json(['value' => $this->settings->givenOr('far.under.two')]);
    }

    public function givenAbsent()
    {
        return response()->json(['value' => $this->settings->givenOr('far.gone')]);
    }

    // Laravel's files, a default only Laravel's own copy of one has, and a file nobody has.
    public function givenName()
    {
        return response()->json(['value' => $this->settings->given('app.name')]);
    }

    public function givenDriver()
    {
        return response()->json(['value' => $this->settings->givenOr('queue.connections.sync.driver')]);
    }

    public function givenMerged()
    {
        return response()->json(['value' => $this->settings->givenOr('app.frontend_url')]);
    }

    public function givenNothing()
    {
        return response()->json(['value' => $this->settings->givenOr('app.gone')]);
    }

    public function givenFile()
    {
        return response()->json(['value' => $this->settings->givenOr('nofile.gone')]);
    }

    public function driver()
    {
        return response()->json(['value' => $this->settings->driver('sync')]);
    }

    public function booted()
    {
        return response()->json(['value' => $this->settings->booted()]);
    }

    public function kept()
    {
        return response()->json(['value' => $this->settings->kept()]);
    }

    public function joined()
    {
        return response()->json(['value' => $this->settings->joined('one')]);
    }

    public function part()
    {
        return response()->json(['value' => $this->settings->part('ne')]);
    }

    public function file()
    {
        return response()->json(['value' => $this->settings->file('far')]);
    }

    public function under()
    {
        return response()->json(['value' => $this->settings->under('under.two')]);
    }

    public function underAbsent()
    {
        return response()->json(['value' => $this->settings->under('gone')]);
    }

    // The provider has a macro of this name. PHP comes to it before the query's own method.
    public function queryMacro()
    {
        return response()->json(['count' => Lantern::query()->whereNotIn('id', [1])->count()]);
    }

    public function staticMacro()
    {
        return response()->json(['count' => Lantern::whereNotIn('id', [1])->count()]);
    }

    // A macro with the name of a method the class has is never called.
    public function ownMethod()
    {
        return response()->json(['text' => Str::upper('a'), 'names' => Lantern::orderBy('id')->get()->pluck('name')]);
    }

    public function eachNothing(Lantern $lantern)
    {
        return view('pages.eachNothing', ['lantern' => $lantern]);
    }

    public function eachKeyed(Lantern $lantern)
    {
        return view('pages.eachKeyed', ['lantern' => $lantern]);
    }

    public function eachElse(Lantern $lantern)
    {
        return view('pages.eachElse', ['lantern' => $lantern]);
    }

    public function eachRow(Tag $tag)
    {
        return view('pages.eachRow', ['tag' => $tag]);
    }

    public function eachText(Lantern $lantern)
    {
        return view('pages.eachText', ['lantern' => $lantern]);
    }

    public function eachHeld()
    {
        return view('pages.eachHeld', ['lanterns' => Tag::orderBy('id')->get()->map(fn (Tag $tag) => $tag->lantern)]);
    }

    public function eachHeldSafe()
    {
        return view('pages.eachHeldSafe', ['lanterns' => Tag::orderBy('id')->get()->map(fn (Tag $tag) => $tag->lantern)]);
    }

    public function eachInCode(Lantern $lantern)
    {
        $n = 0;
        foreach ($lantern->payload as $value) {
            $n++;
        }

        return response()->json(['n' => $n]);
    }

    // A component, an included view and the view's own code loop over what they are given.
    public function givenRow(Tag $tag)
    {
        return view('pages.givenRow', ['tag' => $tag]);
    }

    public function givenModel(Tag $tag)
    {
        return view('pages.givenModel', ['tag' => $tag]);
    }

    public function givenThrough(Tag $tag)
    {
        return view('pages.givenThrough', ['tag' => $tag]);
    }

    public function givenPart(Tag $tag)
    {
        return view('pages.givenPart', ['tag' => $tag]);
    }

    public function givenCode(Tag $tag)
    {
        return view('pages.givenCode', ['tag' => $tag]);
    }

    public function givenItem()
    {
        return view('pages.givenItem', ['tags' => Tag::orderBy('id')->get()]);
    }

    public function givenItemHere()
    {
        return view('pages.givenItemHere', ['tags' => Tag::orderBy('id')->get()]);
    }

    public function givenList()
    {
        return view('pages.givenList', ['tags' => Tag::orderBy('id')->get()]);
    }

    public function givenListThrough()
    {
        return view('pages.givenListThrough', ['tags' => Tag::orderBy('id')->get()]);
    }

    public function givenListPart()
    {
        return view('pages.givenListPart', ['tags' => Tag::orderBy('id')->get()]);
    }

    public function givenColumn(Lantern $lantern)
    {
        return view('pages.givenColumn', ['lantern' => $lantern]);
    }
}
