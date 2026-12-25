<?php

declare(strict_types=1);

namespace App\Weaving;

use RuntimeException;

class WeavingFault extends RuntimeException
{
    public function __construct(
        string $message,
        protected string $reason = 'weaving',
        protected int $httpStatus = 422,
    ) {
        parent::__construct($message);
    }

    public function reason(): string
    {
        return $this->reason;
    }

    public function httpStatus(): int
    {
        return $this->httpStatus;
    }
}
