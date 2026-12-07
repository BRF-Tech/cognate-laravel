<?php

namespace App\Http\Controllers;

use App\Models\Packet;
use Illuminate\Database\Eloquent\ModelNotFoundException;
use Illuminate\Database\QueryException;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use InvalidArgumentException;
use RuntimeException;
use Symfony\Component\HttpKernel\Exception\HttpException;
use Throwable;

/** try/catch in the shapes Cognate translates: every catch returns or throws. */
class TryController
{
    /** The exact class; a variable the block declares is read after it. */
    public function exact(int $id): JsonResponse
    {
        try {
            $packet = Packet::query()->findOrFail($id);
        } catch (ModelNotFoundException $e) {
            return response()->json(['missing' => $id], 404);
        }

        return response()->json(['code' => $packet->code]);
    }

    /** A parent class, and the exception's message. */
    public function parent(int $id): JsonResponse
    {
        try {
            $packet = Packet::query()->findOrFail($id);
        } catch (RuntimeException $e) {
            return response()->json(['caught' => 'runtime', 'message' => $e->getMessage()], 409);
        }

        return response()->json(['code' => $packet->code]);
    }

    /** The first catch that matches runs. */
    public function order(int $id): JsonResponse
    {
        try {
            $packet = Packet::query()->findOrFail($id);
        } catch (InvalidArgumentException $e) {
            return response()->json(['caught' => 'invalid'], 400);
        } catch (RuntimeException $e) {
            return response()->json(['caught' => 'runtime'], 409);
        } catch (Throwable $e) {
            return response()->json(['caught' => 'throwable'], 500);
        }

        return response()->json(['code' => $packet->code]);
    }

    /** One catch for two classes. */
    public function multi(int $id): JsonResponse
    {
        try {
            $packet = Packet::query()->findOrFail($id);
        } catch (InvalidArgumentException|ModelNotFoundException $e) {
            return response()->json(['caught' => 'either', 'message' => $e->getMessage()], 404);
        }

        return response()->json(['code' => $packet->code]);
    }

    /** No catch takes it: Laravel renders it as it would without the try. */
    public function uncaught(int $id): JsonResponse
    {
        try {
            $packet = Packet::query()->findOrFail($id);
        } catch (InvalidArgumentException $e) {
            return response()->json(['caught' => 'invalid'], 400);
        }

        return response()->json(['code' => $packet->code]);
    }

    /** The caught exception thrown again. */
    public function rethrow(int $id): JsonResponse
    {
        try {
            $packet = Packet::query()->findOrFail($id);
        } catch (ModelNotFoundException $e) {
            throw $e;
        }

        return response()->json(['code' => $packet->code]);
    }

    /** Another exception thrown from the catch. */
    public function replace(int $id): JsonResponse
    {
        try {
            $packet = Packet::query()->findOrFail($id);
        } catch (ModelNotFoundException $e) {
            throw new RuntimeException('The packet is gone.');
        }

        return response()->json(['code' => $packet->code]);
    }

    /** abort() inside the block, caught as an HttpException. */
    public function aborted(int $id): JsonResponse
    {
        try {
            if ($id > 100) {
                abort(403, 'Too far.');
            }
            $packet = Packet::query()->findOrFail($id);
        } catch (HttpException $e) {
            return response()->json(['caught' => 'http', 'message' => $e->getMessage()], 418);
        } catch (ModelNotFoundException $e) {
            return response()->json(['caught' => 'model'], 404);
        }

        return response()->json(['code' => $packet->code]);
    }

    /** The database's error. */
    public function database(Request $request): JsonResponse
    {
        try {
            $packet = Packet::query()->where('id', $request->query('id'))->first();
        } catch (QueryException $e) {
            return response()->json(['caught' => 'query'], 400);
        }

        return response()->json(['found' => $packet !== null]);
    }

    /** Any throwable. */
    public function anything(int $id): JsonResponse
    {
        try {
            $packet = Packet::query()->findOrFail($id);
        } catch (Throwable $e) {
            return response()->json(['caught' => 'throwable', 'message' => $e->getMessage()], 404);
        }

        return response()->json(['code' => $packet->code]);
    }
}
