<?php

namespace App\Exceptions;

use RuntimeException;

class DeskException extends RuntimeException
{
    public function __construct(
        string $message,
        protected string $reasonCode = 'failed',
        protected int $httpStatus = 422,
    ) {
        parent::__construct($message);
    }

    public function reason(): string
    {
        return $this->reasonCode;
    }

    public function status(): int
    {
        return $this->httpStatus;
    }

    public static function unknownPermit(): self
    {
        return new self('Unknown permit.', 'unknown_permit', 404);
    }

    public static function permitClosed(): self
    {
        return new self('The permit is closed.', 'permit_closed');
    }

    public static function permitExpired(): self
    {
        return new self('The permit has expired.', 'permit_expired');
    }
}
