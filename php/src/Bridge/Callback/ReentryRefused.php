<?php

declare(strict_types=1);

namespace Cognate\Bridge\Callback;

use Cognate\Bridge\PublicException;
use RuntimeException;

/**
 * RustCallback::send() was called while PHP handles a request from the Rust app (a bridge call or
 * a forwarded request). The Rust app is waiting for that request, so the callback would re-enter
 * it; queue it instead (RustCallback::queue()). A bridge call that throws it answers
 * `500 reentry_refused`.
 */
final class ReentryRefused extends RuntimeException implements PublicException
{
    public static function forCallback(string $name): self
    {
        return new self("The callback `{$name}` was sent while the Rust app waits for this request; re-entry isn't supported, queue it with RustCallback::queue().");
    }
}
