<?php

namespace App\Bridge;

use Phrust\Bridge\PublicException;
use RuntimeException;

/**
 * Written for the bridge, so its message is safe to pass on to the Rust caller.
 */
final class InboxException extends RuntimeException implements PublicException
{
}
