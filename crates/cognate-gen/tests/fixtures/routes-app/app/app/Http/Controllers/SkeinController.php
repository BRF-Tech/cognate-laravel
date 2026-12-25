<?php

namespace App\Http\Controllers;

use App\Models\Skein;
use App\Weaving\WeavingDesk;
use App\Weaving\WeavingFault;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;

/** Counted loops, keyed collections, value objects and exceptions used as values. */
class SkeinController
{
    public function __construct(private readonly WeavingDesk $desk) {}

    /** A counted loop that writes; the counter is read after it. */
    public function store(Request $request): JsonResponse
    {
        $data = $request->validate(['stem' => 'required|string|max:12']);
        $count = $request->integer('count');
        $last = 0;
        for ($number = 1; $number <= $count; $number++) {
            $skein = Skein::create(['code' => $this->desk->freeCode($data['stem']), 'bobbin' => $number]);
            $last = $skein->id;
        }

        return response()->json(['last' => $last, 'next' => $number]);
    }

    /** The body changes what the condition reads. */
    public function walk(Request $request): JsonResponse
    {
        $limit = $request->integer('limit');
        $at = 0;
        $seen = 0;
        while ($at < $limit) {
            $at++;
            if (! Skein::query()->where('id', $at)->exists()) {
                $limit++;
                if ($limit > 12) {
                    break;
                }

                continue;
            }
            $seen++;
        }

        return response()->json(['at' => $at, 'limit' => $limit, 'seen' => $seen]);
    }

    /** A sum that may leave the integers. */
    public function reach(Request $request): JsonResponse
    {
        $sum = $request->integer('from');
        $step = $request->integer('step');
        for ($turn = 0; $turn < 3; $turn++) {
            if (Skein::query()->where('id', 1)->exists()) {
                $sum += $step;
            }
        }

        return response()->json(['sum' => $sum, 'turn' => $turn]);
    }

    public function tally(Request $request): JsonResponse
    {
        $data = $request->validate(['sizes' => 'present|array']);
        $made = 0;
        foreach ($data['sizes'] as $code => $size) {
            $text = (string) $size;
            if ($text === 'skip') {
                continue;
            }
            if ($text === 'stop') {
                break;
            }
            Skein::create(['code' => $code.'='.$text, 'bobbin' => 9]);
            $made++;
        }

        return response()->json(['made' => $made]);
    }

    public function sort(Request $request): JsonResponse
    {
        $skeins = Skein::query()->where('bobbin', $request->integer('bobbin'))->orderBy('id')->get();
        $ready = $skeins->filter(fn (Skein $skein): bool => $skein->held < 5)->values();
        $byCode = $ready->keyBy('code');
        $seven = $byCode->get('7');
        $padded = $byCode->get('07');
        $missing = $byCode->get('none');

        return response()->json([
            'ready' => $ready->map(fn (Skein $skein): int => $skein->id)->all(),
            'order' => $byCode->values()->map(fn (Skein $skein): int => $skein->id)->all(),
            'empty' => $ready->isEmpty(),
            'seven' => $seven?->id,
            'padded' => $padded?->id,
            'missing' => $missing?->id,
        ]);
    }

    public function tie(Request $request): JsonResponse
    {
        $data = $request->validate(['code' => 'required|string|max:12']);
        $id = 0;
        try {
            $id = $this->desk->tie($data['code']);
        } catch (WeavingFault $fault) {
            return response()->json([
                'message' => $fault->getMessage(),
                'reason' => $fault->reason(),
                'status' => $fault->httpStatus(),
            ], 409);
        }

        return response()->json(['id' => $id]);
    }

    public function weave(Request $request, string $pattern, string $zone): JsonResponse
    {
        $weft = $this->desk->weave($pattern, $zone, $request->integer('part'), $request->integer('bobbin'));
        $draft = $weft->draft;
        $first = $weft->first;
        $seven = $weft->skein('7');

        return response()->json([
            'share' => $draft->share,
            'label' => $draft->label,
            'knot' => $draft->knot,
            'first' => $first?->code,
            'seven' => $seven?->id,
        ]);
    }

    /** What the container throws for a class it can't build. */
    public function knot(string $zone): JsonResponse
    {
        $knot = '';
        try {
            $knot = $this->desk->knot($zone);
        } catch (\Throwable $e) {
            return response()->json(['message' => $e->getMessage()], 409);
        }

        return response()->json(['knot' => $knot]);
    }

    /** An array as the request's names make it: its keys, their order and their number. */
    public function sift(Request $request): JsonResponse
    {
        $data = $request->validate(['sizes' => 'present|array']);

        return response()->json(['sizes' => $data['sizes'], 'tag' => $request->input('a_b')]);
    }

    /** Arithmetic outside a loop, which may leave the integers. */
    public function spread(Request $request): JsonResponse
    {
        $from = $request->integer('from');
        $by = $request->integer('by');
        $kind = $request->integer('kind');
        if ($kind === 1) {
            return response()->json(['sum' => $from + $by]);
        }
        if ($kind === 2) {
            return response()->json(['sum' => $from - $by]);
        }
        if ($kind === 3) {
            return response()->json(['sum' => $from * $by]);
        }
        if ($kind === 4) {
            $from++;

            return response()->json(['sum' => $from]);
        }
        if ($kind === 5) {
            $from--;

            return response()->json(['sum' => $from]);
        }
        if ($kind === 6) {
            $from += $by;

            return response()->json(['sum' => $from]);
        }
        $from -= $by;

        return response()->json(['sum' => $from]);
    }

    /** The same on a model's column. */
    public function load(Request $request, int $id): JsonResponse
    {
        $skein = Skein::query()->findOrFail($id);
        $by = $request->integer('by');
        $kind = $request->integer('kind');
        if ($kind === 1) {
            $skein->increment('held', $by);

            return response()->json(['held' => $skein->held]);
        }
        if ($kind === 2) {
            $skein->decrement('held', $by);

            return response()->json(['held' => $skein->held]);
        }
        if ($kind === 3) {
            $skein->held += $by;
            $skein->save();

            return response()->json(['held' => $skein->held]);
        }
        $skein->held -= $by;
        $skein->save();

        return response()->json(['held' => $skein->held]);
    }

    /** What a request sends, as text: PHP converts no array. */
    public function spell(Request $request): JsonResponse
    {
        $kind = $request->integer('kind');
        if ($kind === 1) {
            return response()->json(['text' => (string) $request->input('word', '')]);
        }
        if ($kind === 2) {
            return response()->json(['text' => (string) $request->input('word')]);
        }
        if ($kind === 3) {
            return response()->json(['text' => 'w:'.$request->input('word')]);
        }
        if ($kind === 4) {
            return response()->json(['text' => "w:{$request->input('word', 'none')}!"]);
        }
        if ($kind === 5) {
            return response()->json(['text' => (string) ($request->input('word') ?? 'none')]);
        }
        if ($kind === 6) {
            return response()->json(['text' => (string) $request->query('word')]);
        }
        if ($kind === 7) {
            return response()->json(['text' => 'q:'.$request->query('word')]);
        }
        if ($kind === 8) {
            $skein = Skein::create(['code' => 'w:'.$request->input('word', ''), 'bobbin' => 9]);

            return response()->json(['id' => $skein->id]);
        }
        $text = '';
        try {
            $text = 'w:'.(string) $request->input('word', '');
        } catch (\Throwable $e) {
            return response()->json(['message' => $e->getMessage()], 409);
        }

        return response()->json(['text' => $text]);
    }

    /** PHP goes on with "Array" where the warning is silenced. */
    public function hush(Request $request): JsonResponse
    {
        return response()->json(['text' => @(string) $request->input('word', '')]);
    }
}
