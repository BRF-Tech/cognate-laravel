<?php

namespace App\Http\Controllers;

use App\Http\Resources\BookResource;
use App\Http\Resources\RoomResource;
use App\Http\Resources\ShelfResource;
use App\Models\Book;
use App\Models\Room;
use App\Models\Shelf;
use Illuminate\Http\Request;

class ShelfController
{
    public function index()
    {
        return ShelfResource::collection(Shelf::with('books')->orderBy('id')->get());
    }

    public function books()
    {
        $books = Book::with(['shelf.room'])->orderBy('id')->get();

        return BookResource::collection($books);
    }

    public function show(Shelf $shelf)
    {
        return new ShelfResource($shelf);
    }

    public function full(Shelf $shelf)
    {
        return new ShelfResource($shelf->load('room', 'books.shelf'));
    }

    public function loaded(Shelf $shelf)
    {
        $shelf->load('room');

        return ShelfResource::make($shelf);
    }

    public function store(Request $request)
    {
        $data = $request->validate(['name' => 'required|string']);

        return new ShelfResource(Shelf::create(['name' => $data['name']]));
    }

    public function rename(Request $request, Shelf $shelf)
    {
        $data = $request->validate(['name' => 'required|string']);
        $shelf->update(['name' => $data['name']]);

        return new ShelfResource($shelf);
    }

    public function inside(Shelf $shelf)
    {
        return response()->json(['shelf' => new ShelfResource($shelf)]);
    }

    public function more(Shelf $shelf)
    {
        return (new ShelfResource($shelf))->additional(['meta' => ['kind' => 'shelf']]);
    }

    public function accepted(Shelf $shelf)
    {
        return (new ShelfResource($shelf))->response()->setStatusCode(202);
    }

    public function room(Room $room)
    {
        return new RoomResource($room);
    }
}
