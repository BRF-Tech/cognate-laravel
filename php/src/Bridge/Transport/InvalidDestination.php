<?php

declare(strict_types=1);

namespace Cognate\Bridge\Transport;

use RuntimeException;

/**
 * A URL PHP may not send a request to (see Destination).
 */
final class InvalidDestination extends RuntimeException
{
}
