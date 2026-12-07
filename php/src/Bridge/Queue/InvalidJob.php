<?php

declare(strict_types=1);

namespace Cognate\Bridge\Queue;

use Cognate\Bridge\PublicException;
use RuntimeException;

/**
 * A BridgeJob that can never run: its envelope isn't signed by this app, has expired, or names a
 * call that is no longer possible (not exposed, bad arguments, a user or a model that is gone).
 * The job fails at once, without retries, and the Rust app gets a failed callback when the
 * envelope can be trusted.
 *
 * @phpstan-type BridgeError array{code: string, message: string, exception?: string, trace_id?: string, details?: mixed}
 */
class InvalidJob extends RuntimeException implements PublicException
{
    /**
     * @param  array<string, mixed>|null  $error  the bridge error, as a call would answer it
     */
    public function __construct(string $message, public readonly ?array $error = null, public readonly string $status = 'failed')
    {
        parent::__construct($message);
    }
}
