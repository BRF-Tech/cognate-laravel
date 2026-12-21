<?php

namespace App\Http\Controllers;

use App\Services\Handles\Nested;
use Illuminate\Http\JsonResponse;

class NestedController
{
    public function __construct(private readonly Nested $nested) {}

    public function deep(string $code): JsonResponse
    {
        return response()->json(['label' => $this->nested->deep($code)]);
    }

    public function deeparg(string $code): JsonResponse
    {
        return response()->json(['label' => $this->nested->deeparg($code)]);
    }

    public function deeper(string $code): JsonResponse
    {
        return response()->json(['label' => $this->nested->deeper($code)]);
    }

    public function deepiface(string $code): JsonResponse
    {
        return response()->json(['label' => $this->nested->deepiface($code)]);
    }

    public function deepparam(string $code): JsonResponse
    {
        return response()->json(['label' => $this->nested->deepparam($code)]);
    }

    public function viaarg(string $code): JsonResponse
    {
        return response()->json(['label' => $this->nested->viaarg($code)]);
    }

    public function tempcall(string $code): JsonResponse
    {
        return response()->json(['label' => $this->nested->tempcall($code)]);
    }

    public function ternarycall(string $code): JsonResponse
    {
        return response()->json(['label' => $this->nested->ternarycall($code)]);
    }

    public function ternaryarg(string $code): JsonResponse
    {
        return response()->json(['label' => $this->nested->ternaryarg($code)]);
    }

    public function elementcall(string $code): JsonResponse
    {
        return response()->json(['label' => $this->nested->elementcall($code)]);
    }

    public function sameargs(string $code): JsonResponse
    {
        return response()->json(['label' => $this->nested->sameargs($code)]);
    }

    public function madeinside(string $code): JsonResponse
    {
        return response()->json(['label' => $this->nested->madeinside($code)]);
    }

    public function madeinsidearg(string $code): JsonResponse
    {
        return response()->json(['label' => $this->nested->madeinsidearg($code)]);
    }

    public function argorder(string $code): JsonResponse
    {
        return response()->json(['label' => $this->nested->argorder($code)]);
    }

    public function onlyread(string $code): JsonResponse
    {
        return response()->json(['label' => $this->nested->onlyread($code)]);
    }

    public function printed(string $code): JsonResponse
    {
        return response()->json(['label' => $this->nested->printed($code)]);
    }

    public function handlerDeep(string $code): JsonResponse
    {
        $h = new \App\Services\Handles\Crate(new \App\Services\Handles\Counter);
        $h->inner->bump();
        $label = $h->inner->count();
        return response()->json(['label' => $label]);
    }

    public function handlerDeeparg(string $code): JsonResponse
    {
        $h = new \App\Services\Handles\Crate(new \App\Services\Handles\Counter);
        $this->nested->hit($h->inner);
        $label = $h->inner->count();
        return response()->json(['label' => $label]);
    }
}
