<?php

namespace App\Http\Controllers;

use App\Exceptions\PaymentRefused;
use App\Models\Account;
use App\Services\Ledger;
use App\Support\RateCard;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use RuntimeException;

class PaymentController
{
    public function __construct(private readonly Ledger $ledger) {}

    public function pay(Request $request, Account $account): JsonResponse
    {
        $data = $request->validate(['amount' => 'required|integer|min:1']);

        try {
            $payment = $this->ledger->charge($account, (int) $data['amount']);
        } catch (RuntimeException $e) {
            throw $this->refusal($e);
        }

        return response()->json(['payment' => $payment->id, 'amount' => $payment->amount]);
    }

    public function rates(): JsonResponse
    {
        return response()->json($this->scaled(RateCard::standard()));
    }

    /**
     * @return array<string, list<float>>
     */
    private function scaled(RateCard $card): array
    {
        $out = [];
        foreach ($card->table as $tier => $steps) {
            $out[$tier] = array_map(static fn (float $m): float => round($m * $card->scale, 2), $steps);
        }

        return $out;
    }

    private function refusal(RuntimeException $e): PaymentRefused
    {
        $code = $e->getMessage();
        $status = $code === 'insufficient_funds' ? 409 : 422;

        return new PaymentRefused(match ($code) {
            'insufficient_funds' => 'Not enough money.',
            'over_limit' => 'Over the limit.',
            default => 'Payment failed.',
        }, $code, $status);
    }
}
