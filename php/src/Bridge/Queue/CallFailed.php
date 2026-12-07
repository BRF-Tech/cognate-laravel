<?php

declare(strict_types=1);

namespace Cognate\Bridge\Queue;

use Cognate\Bridge\PublicException;
use RuntimeException;

/**
 * The queued call's method threw (`application_error`). The worker retries it within the job's
 * tries and backoff; the last failure goes to the Rust app as a failed callback with this error.
 */
final class CallFailed extends RuntimeException implements PublicException
{
    /**
     * @param  array<string, mixed>  $error  the bridge error, as a call would answer it
     */
    public function __construct(public readonly array $error)
    {
        parent::__construct((string) ($error['message'] ?? 'The queued call failed.'));
    }
}
