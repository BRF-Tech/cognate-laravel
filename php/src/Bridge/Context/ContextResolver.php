<?php

declare(strict_types=1);

namespace Cognate\Bridge\Context;

/**
 * An app's own way to find a context, by a key the initializer doesn't know, such as an API key
 * or a launch token. Register it next to the initializer:
 *
 *     'contexts' => [
 *         'tenant' => [
 *             'initializer' => Cognate\Bridge\Context\StanclTenancy::class,
 *             'resolvers' => ['api_key' => App\Cognate\TenantByApiKey::class],
 *         ],
 *     ],
 *
 * Compare secrets with hash_equals or look them up by their hash; never log `$value`.
 */
interface ContextResolver
{
    /**
     * The ID of the context `$value` belongs to, or null.
     */
    public function resolve(string $value): ?string;
}
