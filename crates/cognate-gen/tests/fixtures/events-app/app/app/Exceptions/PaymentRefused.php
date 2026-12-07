<?php

namespace App\Exceptions;

use RuntimeException;

class PaymentRefused extends RuntimeException
{
    public function __construct(
        string $message,
        protected string $reason = 'refused',
        protected int $status = 422,
    ) {
        parent::__construct($message);
    }

    public function reason(): string
    {
        return $this->reason;
    }

    public function status(): int
    {
        return $this->status;
    }
}
