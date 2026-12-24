<?php

namespace App\Http\Controllers;

use App\Http\Resources\BookResource;
use App\Models\Book;
use App\Models\Shelf;
use Illuminate\Http\Request;

class BookPageController
{
    public function books(Request $request)
    {
        $books = Book::with('shelf')
            ->orderBy('id')
            ->paginate($request->integer('per_page', 15));

        return BookResource::collection($books);
    }

    public function own()
    {
        return Book::orderByDesc('id')->paginate(2);
    }

    public function json(Shelf $shelf)
    {
        return response()->json($shelf->books()->orderBy('id')->paginate(1)->withQueryString());
    }

    public function kept()
    {
        return BookResource::collection(Book::where('pages', '>', 100)->orderBy('id')->paginate(1)->onEachSide(1)->withQueryString());
    }

    public function simple()
    {
        return Book::orderBy('id')->simplePaginate(8)->withQueryString();
    }

    public function rest(Request $request)
    {
        return BookResource::collection(Book::with('shelf')->orderBy('id')->simplePaginate($request->integer('per_page')));
    }

    public function found(Request $request)
    {
        $books = Book::with('shelf')
            ->when($request->search, fn ($query, $search) => $query->where('title', 'like', "%{$search}%"))
            ->when($request->input('shelf'), function ($query, $shelf) {
                $query->where('shelf_id', $shelf);
            })
            ->when($request->integer('over'), fn ($query, $over) => $query->where(fn ($q) => $q->where('pages', '>', $over)->orWhereNull('pages')))
            ->when($request->filled('loose'), fn ($query) => $query->whereNull('shelf_id'))
            ->orderBy('id')
            ->paginate(5)
            ->withQueryString();

        return BookResource::collection($books);
    }

    public function like(Request $request)
    {
        $pattern = $request->input('pattern', '%');
        $books = Book::where('title', 'LIKE', "{$pattern}")
            ->when($pattern, fn ($query) => $query->where(function ($q) use ($pattern) {
                $q->where('title', 'like', "%{$pattern}")->orWhere('pages', '>=', 200);
            }))
            ->latest('id')
            ->get();

        return response()->json($books);
    }

    public function counted()
    {
        return Shelf::withCount('books')->with('room')->orderBy('id')->paginate(1);
    }

    public function busy()
    {
        $shelves = Shelf::withCount('books')->orderByDesc('id')->simplePaginate(1);

        return response()->json($shelves);
    }
}
