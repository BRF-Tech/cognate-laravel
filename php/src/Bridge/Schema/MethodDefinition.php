<?php

declare(strict_types=1);

namespace Cognate\Bridge\Schema;

/**
 * An exposed method: where it lives, what it takes and what it returns.
 */
final class MethodDefinition
{
    /**
     * @param  array<string, TypeNode>  $parameters  name => type, in declaration order
     * @param  list<string>  $optional  parameters with a default value
     */
    public function __construct(
        public readonly string $service,
        public readonly string $name,
        public readonly string $class,
        public readonly string $phpMethod,
        public readonly array $parameters,
        public readonly array $optional,
        public readonly TypeNode $returns,
        public readonly bool $idempotent,
        public readonly ?string $description,
        public readonly bool $requiresUser = false,
    ) {
    }
}
