<?php

declare(strict_types=1);

namespace Cognate\Bridge;

/**
 * An exception whose message is safe to show to the Rust caller.
 *
 * The bridge never passes an exception's message across by default, because messages often
 * carry file paths, SQL or other internals. Implement this interface on exceptions written for
 * the bridge to opt their message in.
 */
interface PublicException
{
}
