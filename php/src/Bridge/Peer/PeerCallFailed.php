<?php

declare(strict_types=1);

namespace Cognate\Bridge\Peer;

use RuntimeException;

/**
 * A package host's uncaught error (application_error): the package failed or panicked, or it
 * refused a call it couldn't run. Renders as 500, as if the package had thrown in PHP.
 *
 * PHP never makes an exception of a class a host names (a remote party never picks the class PHP
 * throws): the class, its parents and its interfaces travel as data instead, and isA() matches
 * them as a `catch` would.
 */
final class PeerCallFailed extends RuntimeException
{
    /**
     * @param  list<string>  $exceptionChain
     */
    public function __construct(
        string $message,
        public readonly string $errorCode = 'application_error',
        public readonly ?string $exceptionClass = null,
        public readonly array $exceptionChain = [],
        public readonly ?string $traceId = null,
        public readonly int $status = 500,
    ) {
        parent::__construct($message);
    }

    /**
     * Whether the host's exception is a `$class`, by the chain it sent.
     */
    public function isA(string $class): bool
    {
        $class = ltrim($class, '\\');
        foreach ($this->exceptionChain as $known) {
            if (strcasecmp($known, $class) === 0) {
                return true;
            }
        }

        return false;
    }
}
