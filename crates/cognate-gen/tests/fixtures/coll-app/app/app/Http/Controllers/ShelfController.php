<?php

namespace App\Http\Controllers;

use App\Models\Book;
use App\Models\Shelf;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;

class ShelfController
{
    public function index(): JsonResponse
    {
        $shelves = Shelf::query()->with('books.shelf')
            ->where(fn ($q) => $q->where('category', '!=', 'archive')->orWhereNull('category'))
            ->orderBy('id')->get();
        if ($shelves->isEmpty()) {
            return response()->json(['shelves' => []]);
        }

        return response()->json([
            'shelves' => $shelves->map(fn (Shelf $s): array => [
                'name' => $s->nameIn('en'),
                'covers' => $s->books->map(fn ($b) => $b->cover_url)->filter()->take(2)->values()->all(),
                'cheap' => $s->books->filter(fn (Book $b): bool => $b->price < 10)->count(),
                'shown' => $s->books->isNotEmpty() ? $s->books->first()?->title : null,
            ])->values()->all(),
        ]);
    }

    public function store(Request $request): JsonResponse
    {
        $data = $request->validate([
            'name' => 'required|string|max:64',
            'opens_at' => 'nullable|date',
            'count' => 'nullable|integer|min:1|max:5',
        ]);

        $shelf = Shelf::create([
            'name' => $data['name'],
            'opens_at' => $data['opens_at'] ?? null,
        ]);

        $count = $data['count'] ?? 1;
        $made = 0;
        for ($volume = 1; $volume <= $count; $volume++) {
            Book::create([
                'shelf_id' => $shelf->id,
                'title' => 'Volume '.$volume,
                'price' => 5,
            ]);
            $made++;
        }

        return response()->json(['shelf_id' => $shelf->id, 'made' => $made], 201);
    }

    public function summary(string $code): JsonResponse
    {
        $books = Book::query()->orderBy('id')->get();
        $byTitle = $books->keyBy('title');
        $first = $byTitle->get($code);
        $out = [];
        foreach (['a', 'b'] as $k) {
            $out[$k]['count'] = $books->count();
        }
        foreach ($books->filter(fn (Book $b): bool => $b->price > 0) as $b) {
            $out['titles'][] = $b->title;
        }
        $last = $books->take(-1)->first();

        return response()->json([
            'first' => $first ? $first->title : null,
            'last' => $last?->title,
            'out' => $out,
            'shelf' => $books->isEmpty() ? null : $books->first()?->shelf_id,
        ]);
    }
}
