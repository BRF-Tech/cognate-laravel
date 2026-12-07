<?php

declare(strict_types=1);

namespace Cognate\Bridge\Connector;

use RuntimeException;

/**
 * A forward from the connector that this app refuses by its routing table: answered with a
 * signed `409` and an `error` directive naming `$error` (`table_unknown`, `route_not_php`,
 * `route_mismatch`), the route the connector named and the one PHP's router matched.
 */
final class ConnectorRefusal extends RuntimeException
{
    public function __construct(
        public readonly string $error,
        string $message,
        public readonly ?string $expected = null,
        public readonly ?string $matched = null,
    ) {
        parent::__construct($message);
    }
}
