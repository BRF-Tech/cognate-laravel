<?php

namespace App\Http\Controllers;

use App\Services\Handles\Identity;
use Illuminate\Http\JsonResponse;

class IdentityController
{
    public function __construct(private readonly Identity $identity) {}

    public function samename(string $code): JsonResponse
    {
        return response()->json(['label' => $this->identity->samename($code)]);
    }

    public function samekept(string $code): JsonResponse
    {
        return response()->json(['label' => $this->identity->samekept($code)]);
    }

    public function samepoint(string $code): JsonResponse
    {
        return response()->json(['label' => $this->identity->samepoint($code)]);
    }

    public function twopoints(string $code): JsonResponse
    {
        return response()->json(['label' => $this->identity->twopoints($code)]);
    }

    public function equalpoints(string $code): JsonResponse
    {
        return response()->json(['label' => $this->identity->equalpoints($code)]);
    }

    public function inarray(string $code): JsonResponse
    {
        return response()->json(['label' => $this->identity->inarray($code)]);
    }

    public function privequal(string $code): JsonResponse
    {
        return response()->json(['label' => $this->identity->privequal($code)]);
    }

    public function looseequal(string $code): JsonResponse
    {
        return response()->json(['label' => $this->identity->looseequal($code)]);
    }

    public function looseinarray(string $code): JsonResponse
    {
        return response()->json(['label' => $this->identity->looseinarray($code)]);
    }

    public function notsame(string $code): JsonResponse
    {
        return response()->json(['label' => $this->identity->notsame($code)]);
    }

    public function matchobj(string $code): JsonResponse
    {
        return response()->json(['label' => $this->identity->matchobj($code)]);
    }

    public function arraysearch(string $code): JsonResponse
    {
        return response()->json(['label' => $this->identity->arraysearch($code)]);
    }

    public function arraykeys(string $code): JsonResponse
    {
        return response()->json(['label' => $this->identity->arraykeys($code)]);
    }

    public function splid(string $code): JsonResponse
    {
        return response()->json(['label' => $this->identity->splid($code)]);
    }

    public function splhash(string $code): JsonResponse
    {
        return response()->json(['label' => $this->identity->splhash($code)]);
    }

    public function spaceship(string $code): JsonResponse
    {
        return response()->json(['label' => $this->identity->spaceship($code)]);
    }

    public function untypedsame(string $code): JsonResponse
    {
        return response()->json(['label' => $this->identity->untypedsame($code)]);
    }

    public function untypedarrays(string $code): JsonResponse
    {
        return response()->json(['label' => $this->identity->untypedarrays($code)]);
    }

    public function nullsame(string $code): JsonResponse
    {
        return response()->json(['label' => $this->identity->nullsame($code)]);
    }

    public function containsstrict(string $code): JsonResponse
    {
        return response()->json(['label' => $this->identity->containsstrict($code)]);
    }

    public function searchstrict(string $code): JsonResponse
    {
        return response()->json(['label' => $this->identity->searchstrict($code)]);
    }

    public function uniquestrict(string $code): JsonResponse
    {
        return response()->json(['label' => $this->identity->uniquestrict($code)]);
    }

    public function wherestrict(string $code): JsonResponse
    {
        return response()->json(['label' => $this->identity->wherestrict($code)]);
    }

    public function collcontains(string $code): JsonResponse
    {
        return response()->json(['label' => $this->identity->collcontains($code)]);
    }

    public function handlerIdent(string $code): JsonResponse
    {
        $p = new \App\Services\Handles\Point(1);
        $q = $p;
        $label = $q === $p;
        return response()->json(['label' => $label]);
    }

    public function handlerTwopoints(string $code): JsonResponse
    {
        $p = new \App\Services\Handles\Point(1);
        $q = new \App\Services\Handles\Point(1);
        $label = $p === $q;
        return response()->json(['label' => $label]);
    }

    public function handlerEqual(string $code): JsonResponse
    {
        $p = new \App\Services\Handles\Secret(1);
        $q = new \App\Services\Handles\Secret(2);
        $label = $p == $q;
        return response()->json(['label' => $label]);
    }

    public function handlerContainsstrict(string $code): JsonResponse
    {
        $p = new \App\Services\Handles\Point(1);
        $q = new \App\Services\Handles\Point(1);
        $label = collect([$p])->containsStrict($q);
        return response()->json(['label' => $label]);
    }

    public function handlerInarray(string $code): JsonResponse
    {
        $p = new \App\Services\Handles\Point(1);
        $q = new \App\Services\Handles\Point(1);
        $label = in_array($q, [$p], true);
        return response()->json(['label' => $label]);
    }
}
