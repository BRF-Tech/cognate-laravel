<?php

declare(strict_types=1);

namespace Phrust\Audit\PhpStan\Collector;

use PhpParser\Node\Expr\NullsafePropertyFetch;

/**
 * `$post?->author`: same as ModelPropertyFetchCollector.
 */
final class ModelNullsafePropertyFetchCollector extends ModelPropertyFetchCollector
{
    public function getNodeType(): string
    {
        return NullsafePropertyFetch::class;
    }
}
