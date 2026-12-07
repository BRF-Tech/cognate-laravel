<?php

declare(strict_types=1);

namespace App\Exceptions;

use RuntimeException;

class NoteException extends RuntimeException
{
    public function __construct(
        string $message,
        protected string $reason = 'note_error',
        protected int $status = 409,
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
