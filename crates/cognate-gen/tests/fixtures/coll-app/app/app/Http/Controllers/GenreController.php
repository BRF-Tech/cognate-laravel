<?php

declare(strict_types=1);

namespace App\Http\Controllers;

use App\Models\Book;
use App\Models\Shelf;
use App\Support\GenreCatalog;
use App\Support\PageStyle;
use Illuminate\Contracts\View\View;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\RedirectResponse;

/** Genres, copies and the catalog's pages: the generators' v0.11 rules. */
class GenreController
{
    public function featured(): JsonResponse
    {
        $rows = Shelf::query()->orderBy('id')->get()
            ->map(function (Shelf $s): ?array {
                $genre = app(GenreCatalog::class)->find((string) $s->category);
                if ($genre === null) {
                    return null;
                }

                return ['name' => $s->name, 'genre' => $genre->label, 'aisles' => count($genre->aisles)];
            })
            ->filter()
            ->values()
            ->all();

        $tags = Shelf::query()->whereNotNull('labels')->orderBy('id')->get()
            ->flatMap(fn (Shelf $s): array => $s->labels ?? [])
            ->map(fn (string $t): string => str_contains($t, ':') ? $t : 'tag:'.$t)
            ->unique()
            ->values()
            ->all();

        return response()->json([
            'rows' => $rows,
            'tags' => $tags,
            'joined' => trim('# '.implode(' ', $tags)),
            'quiet' => mb_strtolower('ÇAĞRI Ünal'),
        ]);
    }

    public function copies(string $code): JsonResponse
    {
        $book = Book::query()->where('title', $code)->first();
        abort_if($book === null, 404);

        $copies = $book->shelf
            ? $book->shelf->books()->get(['id', 'title', 'price'])
                ->map(fn (Book $b): array => ['title' => $b->title, 'tag' => $b->priceTag()])
                ->values()
                ->all()
            : [];

        return response()->json(['copies' => $copies]);
    }

    public function stock(string $name): RedirectResponse
    {
        $shelf = Shelf::query()->firstOrNew(['name' => $name]);
        $shelf->labels = ['en' => $name, 'path' => 'a/b'];
        if (! $shelf->exists) {
            $shelf->category = 'new';
        }
        $shelf->save();

        $book = $shelf->books()->firstOrCreate(['title' => 'Guide to '.$name], ['price' => 3]);

        return redirect()->away(url('/shelves/'.$shelf->id).'?book='.$book->id);
    }

    public function page(string $kind): View
    {
        $style = new PageStyle($kind);

        return view($style->view(), ['kind' => $kind, 'size' => $style->size()]);
    }
}
