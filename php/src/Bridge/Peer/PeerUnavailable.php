<?php

declare(strict_types=1);

namespace Cognate\Bridge\Peer;

use Symfony\Component\HttpKernel\Exception\HttpException;

/**
 * No usable answer from a package host: it couldn't be reached, timed out, answered without its
 * signature, missed its deadline (deadline_exceeded) or serves another schema
 * (schema_mismatch). Renders as 502 Bad Gateway, without the host's message.
 */
final class PeerUnavailable extends HttpException
{
    public function __construct(string $message, public readonly bool $retryable = false)
    {
        parent::__construct(502, $message);
    }
}
