<?php

namespace App\Http\Controllers;

use App\Services\Handles\Parents;
use Illuminate\Http\JsonResponse;

class ParentsController
{
    public function __construct(private readonly Parents $parents) {}

    public function subparam(string $code): JsonResponse
    {
        return response()->json(['label' => $this->parents->subparam($code)]);
    }

    public function subdirect(string $code): JsonResponse
    {
        return response()->json(['label' => $this->parents->subdirect($code)]);
    }

    public function subnull(string $code): JsonResponse
    {
        return response()->json(['label' => $this->parents->subnull($code)]);
    }

    public function subreturn(string $code): JsonResponse
    {
        return response()->json(['label' => $this->parents->subreturn($code)]);
    }

    public function subdirectret(string $code): JsonResponse
    {
        return response()->json(['label' => $this->parents->subdirectret($code)]);
    }

    public function subprop(string $code): JsonResponse
    {
        return response()->json(['label' => $this->parents->subprop($code)]);
    }

    public function subclosure(string $code): JsonResponse
    {
        return response()->json(['label' => $this->parents->subclosure($code)]);
    }

    public function subinst(string $code): JsonResponse
    {
        return response()->json(['label' => $this->parents->subinst($code)]);
    }

    public function subcaught(string $code): JsonResponse
    {
        return response()->json(['label' => $this->parents->subcaught($code)]);
    }

    public function subiface(string $code): JsonResponse
    {
        return response()->json(['label' => $this->parents->subiface($code)]);
    }

    public function subinsttyped(string $code): JsonResponse
    {
        return response()->json(['label' => $this->parents->subinsttyped($code)]);
    }

    public function instiface(string $code): JsonResponse
    {
        return response()->json(['label' => $this->parents->instiface($code)]);
    }

    public function instdeep(string $code): JsonResponse
    {
        return response()->json(['label' => $this->parents->instdeep($code)]);
    }

    public function instdeeptyped(string $code): JsonResponse
    {
        return response()->json(['label' => $this->parents->instdeeptyped($code)]);
    }

    public function ifacedeep(string $code): JsonResponse
    {
        return response()->json(['label' => $this->parents->ifacedeep($code)]);
    }

    public function ifaceenum(string $code): JsonResponse
    {
        return response()->json(['label' => $this->parents->ifaceenum($code)]);
    }

    public function instframework(string $code): JsonResponse
    {
        return response()->json(['label' => $this->parents->instframework($code)]);
    }

    public function isa(string $code): JsonResponse
    {
        return response()->json(['label' => $this->parents->isa($code)]);
    }

    public function issub(string $code): JsonResponse
    {
        return response()->json(['label' => $this->parents->issub($code)]);
    }

    public function insttypediface(string $code): JsonResponse
    {
        return response()->json(['label' => $this->parents->insttypediface($code)]);
    }

    public function insttypedother(string $code): JsonResponse
    {
        return response()->json(['label' => $this->parents->insttypedother($code)]);
    }

    public function phpinterface(string $code): JsonResponse
    {
        return response()->json(['label' => $this->parents->phpinterface($code)]);
    }

    public function handlerCatchany(string $code): JsonResponse
    {
        try {
            $label = $this->parents->fromList();
        } catch (\Throwable $e) {
            $label = 'caught';
        }
        return response()->json(['label' => $label]);
    }

    public function handlerCatchparent(string $code): JsonResponse
    {
        try {
            $label = $this->parents->lose();
        } catch (\App\Services\Handles\Lost $e) {
            $label = 'lost';
        }
        return response()->json(['label' => $label]);
    }

    public function insttypedclass(string $code): JsonResponse
    {
        return response()->json(['label' => $this->parents->insttypedclass($code)]);
    }

    public function handlerCatchReturn(string $code): JsonResponse
    {
        $label = '';
        try {
            $label = $this->parents->fromList();
        } catch (\Throwable $e) {
            return response()->json(['label' => 'caught']);
        }
        return response()->json(['label' => $label]);
    }
}
