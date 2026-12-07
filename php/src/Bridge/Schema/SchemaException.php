<?php

declare(strict_types=1);

namespace Cognate\Bridge\Schema;

use LogicException;

/**
 * An exposed method whose signature can't cross the bridge, or a bridge service that is set up
 * wrong. Raised while the schema is built, so the problem shows up at deploy time (health check,
 * `php artisan cognate:schema`) instead of on the first call.
 */
final class SchemaException extends LogicException
{
}
