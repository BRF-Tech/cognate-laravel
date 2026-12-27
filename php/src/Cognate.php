<?php

declare(strict_types=1);

namespace Cognate;

/**
 * Cognate for Laravel: PHP side of the Laravel PHP to Laravel Rust bridge.
 *
 * Beta. Phase 1: the auditor's PHP side, `vendor/bin/cognate-facts` (PHPStan + Larastan
 * type facts, route:list, model:show and the optional lazy-loading recorder; see
 * docs/php-facts.md), whose JSON `cargo cognate audit` reads. Phase 2 adds the bridge worker
 * endpoint and the allow-listed service registry.
 */
final class Cognate
{
    public const VERSION = '0.1.0-beta.1';
}
