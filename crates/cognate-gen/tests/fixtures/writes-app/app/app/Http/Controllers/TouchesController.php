<?php

namespace App\Http\Controllers;

use App\Models\Book;
use App\Models\Leaf;
use App\Models\Page;
use App\Models\Sheet;
use Illuminate\Http\JsonResponse;

class TouchesController
{
    /** `$touches`: create(). */
    public function pageCreate(string $code): JsonResponse
    {
        $book = Book::where('label', $code)->firstOrFail();
        Page::create(['book_id' => $book->id, 'label' => $code, 'hits' => 1]);

        return response()->json([
            'rows' => Page::where('label', $code)->count(),
            'touched' => Book::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `$touches`: update([..]). */
    public function pageUpdate(string $code): JsonResponse
    {
        $row = Page::where('label', $code)->firstOrFail();
        $row->update(['hits' => 2]);

        return response()->json([
            'rows' => Page::where('label', $code)->count(),
            'touched' => Book::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `$touches`: save(). */
    public function pageSave(string $code): JsonResponse
    {
        $row = Page::where('label', $code)->firstOrFail();
        $row->hits = 2;
        $row->save();

        return response()->json([
            'rows' => Page::where('label', $code)->count(),
            'touched' => Book::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `$touches`: save() with nothing changed. */
    public function pageSame(string $code): JsonResponse
    {
        $row = Page::where('label', $code)->firstOrFail();
        $row->update(['hits' => 1]);

        return response()->json([
            'rows' => Page::where('label', $code)->count(),
            'touched' => Book::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `$touches`: updateOrCreate(). */
    public function pageUpserted(string $code): JsonResponse
    {
        Page::updateOrCreate(['label' => $code], ['hits' => 2]);

        return response()->json([
            'rows' => Page::where('label', $code)->count(),
            'touched' => Book::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `$touches`: forceFill([..])->saveQuietly(). */
    public function pageForced(string $code): JsonResponse
    {
        $row = Page::where('label', $code)->firstOrFail();
        $row->forceFill(['hits' => 2])->saveQuietly();

        return response()->json([
            'rows' => Page::where('label', $code)->count(),
            'touched' => Book::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `$touches`: increment() touches nothing. */
    public function pageIncrement(string $code): JsonResponse
    {
        $row = Page::where('label', $code)->firstOrFail();
        $row->increment('hits');

        return response()->json([
            'rows' => Page::where('label', $code)->count(),
            'touched' => Book::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `$touches`: a query's update([..]) touches nothing. */
    public function pageMass(string $code): JsonResponse
    {
        Page::where('label', $code)->update(['hits' => 2]);

        return response()->json([
            'rows' => Page::where('label', $code)->count(),
            'touched' => Book::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** The app's trait sets `$touches`: create(). */
    public function sheetCreate(string $code): JsonResponse
    {
        $book = Book::where('label', $code)->firstOrFail();
        Sheet::create(['book_id' => $book->id, 'label' => $code, 'hits' => 1]);

        return response()->json([
            'rows' => Sheet::where('label', $code)->count(),
            'touched' => Book::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** The app's trait sets `$touches`: update([..]). */
    public function sheetUpdate(string $code): JsonResponse
    {
        $row = Sheet::where('label', $code)->firstOrFail();
        $row->update(['hits' => 2]);

        return response()->json([
            'rows' => Sheet::where('label', $code)->count(),
            'touched' => Book::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `$touches = []`: update([..]). */
    public function leafUpdate(string $code): JsonResponse
    {
        $row = Leaf::where('label', $code)->firstOrFail();
        $row->update(['label' => $code]);

        return response()->json([
            'rows' => Leaf::where('label', $code)->count(),
            'touched' => Book::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** A relation's create() sets its key past `$fillable`. */
    public function leafCreate(string $code): JsonResponse
    {
        $book = Book::where('label', $code)->firstOrFail();
        $book->leaves()->create(['label' => $code]);

        return response()->json([
            'rows' => Leaf::where('label', $code)->count(),
            'touched' => Book::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }
}
