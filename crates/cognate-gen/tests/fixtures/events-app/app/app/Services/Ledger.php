<?php

namespace App\Services;

use App\Events\PaymentSettled;
use App\Models\Account;
use App\Models\Payment;
use RuntimeException;

final class Ledger
{
    public function charge(Account $account, int $amount): Payment
    {
        if ($amount > 1000) {
            throw new RuntimeException('over_limit');
        }
        if ($account->balance < $amount) {
            throw new RuntimeException('insufficient_funds');
        }

        $account->balance -= $amount;
        $account->save();

        $payment = Payment::create([
            'account_id' => $account->id,
            'amount' => $amount,
        ]);

        PaymentSettled::dispatch($payment->id, 'card');

        return $payment;
    }
}
