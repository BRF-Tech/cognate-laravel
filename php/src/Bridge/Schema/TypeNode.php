<?php

declare(strict_types=1);

namespace Cognate\Bridge\Schema;

/**
 * One type in an exposed signature, as the bridge understands it. The schema, the argument
 * decoder and the result encoder all walk the same nodes.
 *
 * Kinds:
 * - `int`, `float`, `string`, `bool`: JSON scalars.
 * - `null`: a `void` or `null` return.
 * - `datetime`: an RFC 3339 string; `class` is the PHP class to build.
 * - `list`: a JSON array of `item`.
 * - `map`: a JSON object with string keys and `item` values.
 * - `enum`: a backed enum; `class`, `backing` (`string` or `int`), `cases` (the values) and
 *   `caseNames` (the case names, in the same order).
 * - `model`: an Eloquent model reference `{"type": alias, "id": key}`; `class`, `alias`,
 *   `keyType` (`int` or `string`).
 * - `data`: a data class built from its public promoted constructor parameters; `class`,
 *   `properties` (name => TypeNode, constructor order), `optional` (names with a default).
 *
 * `enum`, `model` and `data` nodes are shared: every use of a class points to the same node,
 * which the schema writes once under `$defs` (`defName`).
 */
final class TypeNode
{
    /**
     * @param  array<string, TypeNode>  $properties
     * @param  list<string>  $optional
     * @param  list<string|int>  $cases
     * @param  list<string>  $caseNames
     */
    public function __construct(
        public string $kind,
        public bool $nullable = false,
        public ?TypeNode $item = null,
        public ?string $class = null,
        public ?string $alias = null,
        public ?string $keyType = null,
        public ?string $backing = null,
        public array $cases = [],
        public array $properties = [],
        public array $optional = [],
        public ?string $defName = null,
        public array $caseNames = [],
    ) {
    }

    /**
     * The same type, nullable. Shared nodes stay shared: the copy only differs in `nullable`.
     */
    public function nullable(): self
    {
        if ($this->nullable) {
            return $this;
        }

        $copy = clone $this;
        $copy->nullable = true;

        return $copy;
    }

    public function isDefinition(): bool
    {
        return in_array($this->kind, ['enum', 'model', 'data'], true);
    }

    public function describe(): string
    {
        $base = match ($this->kind) {
            'list' => 'list<'.($this->item?->describe() ?? '?').'>',
            'map' => 'array<string, '.($this->item?->describe() ?? '?').'>',
            'enum', 'model', 'data', 'datetime' => (string) $this->class,
            default => $this->kind,
        };

        return $this->nullable ? '?'.$base : $base;
    }
}
