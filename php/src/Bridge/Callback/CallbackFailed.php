<?php

declare(strict_types=1);

namespace Cognate\Bridge\Callback;

use RuntimeException;

/**
 * A callback didn't reach the Rust app, or the Rust app didn't accept it with a signed answer.
 * `$retryable` says whether sending it again may help (the Rust app was unreachable, timed out or
 * answered 5xx); a refused callback (unknown name, bad signature) is not.
 */
final class CallbackFailed extends RuntimeException
{
    public function __construct(string $message, public readonly bool $retryable, public readonly ?int $status = null)
    {
        parent::__construct($message);
    }
}
