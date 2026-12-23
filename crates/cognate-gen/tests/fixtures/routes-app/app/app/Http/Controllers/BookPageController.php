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
}
