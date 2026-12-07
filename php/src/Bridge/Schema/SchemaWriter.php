<?php

declare(strict_types=1);

namespace Cognate\Bridge\Schema;

use stdClass;

/**
 * Writes the schema document (`GET /_cognate-bridge/schema`, `php artisan cognate:schema`): JSON Schema
 * (draft 2020-12) for every exposed method's arguments and result, the shared definitions under
 * `$defs`, and the digest. `x-cognate-*` keys carry what JSON Schema can't say: parameter and
 * property order, model aliases, enum names and case names.
 */
final class SchemaWriter
{
    public const PROTOCOL = 'cognate.bridge/1';

    /**
     * @param  array<string, array<string, MethodDefinition>>  $services
     * @param  array<string, TypeNode>  $definitions
     * @return array<string, mixed>
     */
    public static function document(array $services, array $definitions): array
    {
        ksort($services, SORT_STRING);
        $serviceSchemas = [];
        foreach ($services as $service => $methods) {
            ksort($methods, SORT_STRING);
            $methodSchemas = [];
            foreach ($methods as $method) {
                $methodSchemas[$method->name] = self::method($method);
            }
            $serviceSchemas[$service] = ['methods' => $methodSchemas === [] ? new stdClass : $methodSchemas];
        }

        ksort($definitions, SORT_STRING);
        $defs = [];
        foreach ($definitions as $name => $node) {
            $defs[$name] = self::definition($node);
        }

        $document = [
            '$schema' => 'https://json-schema.org/draft/2020-12/schema',
            'protocol' => self::PROTOCOL,
            'services' => $serviceSchemas === [] ? new stdClass : $serviceSchemas,
            '$defs' => $defs === [] ? new stdClass : $defs,
        ];
        $document['digest'] = Canonical::digest($document);

        return $document;
    }

    /**
     * @return array<string, mixed>
     */
    private static function method(MethodDefinition $method): array
    {
        $schema = [];
        if ($method->description !== null) {
            $schema['description'] = $method->description;
        }
        $schema['idempotent'] = $method->idempotent;
        // Only when set, so the schemas (and digests) of methods without it don't change.
        if ($method->requiresUser) {
            $schema['acting_as'] = 'required';
        }
        $schema['params'] = self::object($method->parameters, array_values(array_diff(array_keys($method->parameters), $method->optional)));
        $schema['returns'] = self::type($method->returns);

        return $schema;
    }

    /**
     * @param  array<string, TypeNode>  $properties
     * @param  list<string>  $required
     * @return array<string, mixed>
     */
    private static function object(array $properties, array $required): array
    {
        $schemas = [];
        foreach ($properties as $name => $node) {
            $schemas[$name] = self::type($node);
        }

        return [
            'type' => 'object',
            'properties' => $schemas === [] ? new stdClass : $schemas,
            'required' => $required,
            'additionalProperties' => false,
            'x-cognate-order' => array_keys($properties),
        ];
    }

    /**
     * @return array<string, mixed>
     */
    private static function type(TypeNode $node): array
    {
        $schema = match ($node->kind) {
            'int' => ['type' => 'integer'],
            'float' => ['type' => 'number'],
            'string' => ['type' => 'string'],
            'bool' => ['type' => 'boolean'],
            'null' => ['type' => 'null'],
            'datetime' => ['type' => 'string', 'format' => 'date-time'],
            // A file sent with the call (multipart), and a binary result: neither is JSON.
            'upload' => ['type' => 'string', 'contentEncoding' => 'binary', 'x-cognate-upload' => true],
            'download' => ['type' => 'string', 'contentEncoding' => 'binary', 'x-cognate-bridge-download' => true],
            'list' => ['type' => 'array', 'items' => self::type($node->item ?? new TypeNode('null'))],
            'map' => ['type' => 'object', 'additionalProperties' => self::type($node->item ?? new TypeNode('null'))],
            default => ['$ref' => '#/$defs/'.$node->defName],
        };

        if ($node->nullable && $node->kind !== 'null') {
            return ['anyOf' => [$schema, ['type' => 'null']]];
        }

        return $schema;
    }

    /**
     * @return array<string, mixed>
     */
    private static function definition(TypeNode $node): array
    {
        return match ($node->kind) {
            'enum' => [
                'type' => $node->backing === 'int' ? 'integer' : 'string',
                'enum' => $node->cases,
                'x-cognate-enum' => $node->defName,
                'x-cognate-cases' => $node->caseNames,
            ],
            'model' => [
                'type' => 'object',
                'properties' => [
                    'type' => ['const' => $node->alias],
                    'id' => ['type' => $node->keyType === 'int' ? 'integer' : 'string'],
                ],
                'required' => ['type', 'id'],
                'additionalProperties' => false,
                'x-cognate-model' => $node->alias,
                'x-cognate-order' => ['type', 'id'],
            ],
            default => self::object($node->properties, array_values(array_diff(array_keys($node->properties), $node->optional))),
        };
    }
}
