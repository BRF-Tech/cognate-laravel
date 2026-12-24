<?php

namespace App\Http\Controllers;

use App\Models\Book;
use Illuminate\Http\Request;

/** Text a request sent, compared with an integer column: the database reads it. */
class TextKeyController
{
    public function same(string $text)
    {
        return response()->json(Book::where('id', $text)->orderBy('id')->pluck('id'));
    }

    public function shelf(string $text)
    {
        return response()->json(Book::where('shelf_id', $text)->orderBy('id')->pluck('id'));
    }

    public function other(string $text)
    {
        return response()->json(Book::where('id', '!=', $text)->orderBy('id')->pluck('id'));
    }

    public function below(string $text)
    {
        return response()->json(Book::where('id', '<', $text)->orderBy('id')->pluck('id'));
    }

    public function either(string $text)
    {
        return response()->json(Book::where(fn ($query) => $query->where('id', $text)->orWhere('title', $text))->orderBy('id')->pluck('id'));
    }

    public function found(string $text)
    {
        $book = Book::find($text);

        return response()->json(['title' => $book?->title]);
    }

    public function sure(string $text)
    {
        $book = Book::findOrFail($text);

        return response()->json(['title' => $book->title]);
    }

    public function asked(Request $request)
    {
        return response()->json(Book::where('id', $request->input('id'))->orderBy('id')->pluck('id'));
    }

    public function askedShelf(Request $request)
    {
        return response()->json(Book::where('shelf_id', $request->input('id'))->orderBy('id')->pluck('id'));
    }

    public function askedFound(Request $request)
    {
        $book = Book::find($request->input('id'));

        return response()->json(['title' => $book?->title]);
    }

    public function listed(Request $request)
    {
        return response()->json(Book::whereIn('id', $request->input('ids', []))->orderBy('id')->pluck('id'));
    }

    public function maybe(Request $request)
    {
        return response()->json(Book::query()->when($request->input('id'), fn ($query, $id) => $query->where('id', $id))->orderBy('id')->pluck('id'));
    }

    public function bound(Book $book)
    {
        return response()->json(['title' => $book->title]);
    }
}
