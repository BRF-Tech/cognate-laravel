<?php

declare(strict_types=1);

namespace Cognate\Bridge;

use Attribute;

/**
 * Marks a class as a bridge service and its methods as callable from Laravel Rust.
 *
 * Only methods carrying this attribute can be called, and only on classes that carry it too and
 * are listed in `cognate-bridge.services`. Nothing else in the application is reachable through
 * the bridge.
 *
 *     #[Expose('media')]
 *     final class MediaService
 *     {
 *         #[Expose]
 *         public function add(Post $post, string $path, string $collection = 'default'): MediaDto { ... }
 *
 *         #[Expose(idempotent: true)]
 *         public function list(Post $post): array { ... }
 *     }
 *
 * On a class, `name` is the service name the Rust client uses (lowercase letters, digits and
 * underscores; default: the class name without a "Service" suffix, in snake_case). On a method,
 * `name` replaces the method name on the wire. `idempotent: true` tells the Rust client that a
 * failed call may be retried; leave it off for anything that writes.
 */
#[Attribute(Attribute::TARGET_CLASS | Attribute::TARGET_METHOD)]
final class Expose
{
    public function __construct(
        public readonly ?string $name = null,
        public readonly bool $idempotent = false,
        public readonly ?string $actingAs = null,
    ) {
    }

    public const ACTING_AS_REQUIRED = 'required';

    public const ACTING_AS_OPTIONAL = 'optional';
}
