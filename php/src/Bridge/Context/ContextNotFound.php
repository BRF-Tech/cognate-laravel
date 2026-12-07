<?php

declare(strict_types=1);

namespace Cognate\Bridge\Context;

use RuntimeException;

/**
 * There is no context with the ID a call asked for. The bridge answers 404 `context_not_found`.
 */
final class ContextNotFound extends RuntimeException
{
}
