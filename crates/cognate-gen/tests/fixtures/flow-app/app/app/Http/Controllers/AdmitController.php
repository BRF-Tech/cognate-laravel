<?php

namespace App\Http\Controllers;

use App\Models\Visit;
use App\Services\PermitDesk;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;

class AdmitController extends DeskController
{
    public function __construct(private readonly PermitDesk $desk) {}

    public function store(Request $request): JsonResponse
    {
        $this->requireScope($request, 'admit');

        $data = $request->validate([
            'holder' => 'required|string|max:40',
            'code' => 'required|string|max:40',
            'note' => 'nullable|string|max:100',
        ]);

        $visit = $this->desk->admit($data['holder'], $data['code'], $data['note'] ?? null);

        return response()->json($this->summary($visit), 201);
    }

    public function show(Request $request, string $visit): JsonResponse
    {
        $this->requireScope($request, 'read');

        return response()->json($this->summary(Visit::findOrFail($visit)));
    }

    /** @return array<string, mixed> */
    private function summary(Visit $visit): array
    {
        $permit = $visit->permit;

        return [
            'id' => $visit->id,
            'status' => $visit->status,
            'permit' => [
                'code' => $permit?->code,
                'left' => max(0, ($permit?->max_uses ?? 0) - ($permit?->uses ?? 0)),
            ],
            'stamp_hash' => $visit->stamp_hash,
            'meta' => $visit->meta ?? [],
        ];
    }
}
