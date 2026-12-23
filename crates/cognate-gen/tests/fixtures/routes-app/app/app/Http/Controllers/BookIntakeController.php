<?php

namespace App\Http\Controllers;

use App\Http\Resources\BookIntakeResource;
use App\Models\Book;
use Illuminate\Http\Request;

/** Models a request creates without every column, and updates with the keys it may leave out. */
class BookIntakeController
{
    public function store()
    {
        $book = Book::create(['title' => 'Reefs', 'pages' => 9]);

        return new BookIntakeResource($book);
    }

    public function plain()
    {
        $book = Book::create(['title' => 'Reefs', 'pages' => 9]);

        return response()->json(['title' => $book->title, 'copies' => $book->copies]);
    }

    public function branch()
    {
        $book = Book::create(['title' => 'Reefs', 'pages' => 9]);
        if ($book->copies) {
            return response()->json(['copies' => 'some']);
        }

        return response()->json(['copies' => 'none']);
    }

    public function bound()
    {
        $book = Book::create(['title' => 'Reefs', 'pages' => 9]);

        return response()->json(['stock' => $book->stock->value]);
    }

    public function given()
    {
        $book = Book::create(['title' => 'Reefs', 'pages' => 9, 'copies' => 3]);

        return response()->json(['title' => $book->title, 'copies' => $book->copies]);
    }

    public function page()
    {
        $book = Book::create(['title' => 'Reefs', 'pages' => 9]);

        return view('books.intake', ['book' => $book]);
    }

    public function change(Request $request, Book $book)
    {
        $book->update($request->validate([
            'title' => 'sometimes|required|string|max:9',
            'pages' => 'required|sometimes|integer',
            'shelf_id' => 'sometimes|nullable|integer',
        ]));

        return new BookIntakeResource($book);
    }
}
