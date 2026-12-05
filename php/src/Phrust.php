<?php

declare(strict_types=1);

namespace Phrust;

/**
 * Phrust for Laravel: PHP side of the Laravel PHP to Laravel Rust bridge.
 *
 * Pre-alpha. Phase 1: the auditor's PHP side, `vendor/bin/phrust-facts` (PHPStan + Larastan
 * type facts, route:list, model:show and the optional lazy-loading recorder; see
 * docs/php-facts.md), whose JSON `cargo phrust audit` reads. Phase 2 adds the bridge worker
 * endpoint and the allow-listed service registry.
 */
final class Phrust
{
    public const VERSION = '0.0.1';
}
