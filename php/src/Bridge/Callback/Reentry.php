<?php

declare(strict_types=1);

namespace Cognate\Bridge\Callback;

/**
 * Whether PHP is handling a request from the Rust app right now: a bridge call (VerifyBridgeRequest)
 * or a forwarded request (ForwardedRequests). The Rust side waits for that request's answer, so a
 * synchronous callback into it from here would be re-entry (Rust -> PHP -> Rust in one call),
 * which v1 doesn't support: RustCallback::send() refuses it, and RustCallback::queue() sends the
 * callback from a queue worker afterwards.
 *
 * A counter rather than a flag, and always reset in `finally`: under Octane and FrankenPHP's
 * worker mode the static outlives the request.
 */
final class Reentry
{
    private static int $depth = 0;

    public static function enter(): void
    {
        self::$depth++;
    }

    public static function leave(): void
    {
        self::$depth = max(0, self::$depth - 1);
    }

    public static function active(): bool
    {
        return self::$depth > 0;
    }
}
