<?php

declare(strict_types=1);

namespace Cognate\Bridge;

use RuntimeException;
use Throwable;

/**
 * A failure the bridge reports to the Rust caller as `{"ok": false, "error": {...}}`.
 *
 * `message` is written by the bridge (or comes from a PublicException) and never carries a file
 * path, a stack trace or an SQL statement.
 */
final class BridgeException extends RuntimeException
{
    /**
     * @param  array<string, mixed>|null  $details
     */
    public function __construct(
        public readonly int $status,
        public readonly string $errorCode,
        string $message,
        public readonly ?string $exceptionClass = null,
        public readonly ?string $traceId = null,
        public readonly ?array $details = null,
        ?Throwable $previous = null,
    ) {
        parent::__construct($message, 0, $previous);
    }

    public static function unauthorized(string $code, string $message): self
    {
        return new self(401, $code, $message);
    }

    public static function forbidden(string $code, string $message): self
    {
        return new self(403, $code, $message);
    }

    public static function notExposed(): self
    {
        return new self(404, 'not_exposed', 'No exposed method has this service and method name.');
    }

    public static function invalidArguments(string $message): self
    {
        return new self(422, 'invalid_arguments', $message);
    }

    public static function badRequest(string $message): self
    {
        return new self(400, 'bad_request', $message);
    }

    /**
     * @return array<string, mixed>
     */
    public function toArray(): array
    {
        $error = [
            'code' => $this->errorCode,
            'message' => $this->getMessage(),
        ];
        if ($this->exceptionClass !== null) {
            $error['exception'] = $this->exceptionClass;
        }
        if ($this->traceId !== null) {
            $error['trace_id'] = $this->traceId;
        }
        if ($this->details !== null) {
            $error['details'] = $this->details;
        }

        return $error;
    }
}
