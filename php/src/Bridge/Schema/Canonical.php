<?php

declare(strict_types=1);

namespace Cognate\Bridge\Schema;

use stdClass;

/**
 * The schema digest: SHA-256 of the schema's canonical JSON, without its `digest` key and
 * without any `description` (documentation can change without changing the contract).
 *
 * Canonical JSON: object keys sorted bytewise, no whitespace, strings with slashes, Unicode and
 * line terminators unescaped. The Rust generator (`cognate-bridge-gen`) computes the same digest
 * from a schema file and refuses a file whose digest doesn't match.
 */
final class Canonical
{
    public static function digest(array|stdClass $schema): string
    {
        $schema = (array) $schema;
        unset($schema['digest']);

        return 'sha256:'.hash('sha256', self::encode(self::stripDescriptions($schema)));
    }

    public static function encode(mixed $value): string
    {
        if ($value instanceof stdClass) {
            $value = (array) $value;
            if ($value === []) {
                return '{}';
            }

            return self::object($value);
        }
        if (is_array($value)) {
            if (! array_is_list($value)) {
                return self::object($value);
            }
            // A loop, not array_map(self::encode(...), $value): PHP 8.3's function JIT
            // (opcache.jit=1235, setup-php's default) segfaults on that closure once this
            // recursive method is hot, which it is on every bridge request (the schema digest).
            $items = [];
            foreach ($value as $item) {
                $items[] = self::encode($item);
            }

            return '['.implode(',', $items).']';
        }

        return json_encode($value, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_LINE_TERMINATORS | JSON_PRESERVE_ZERO_FRACTION | JSON_THROW_ON_ERROR);
    }

    /**
     * @param  array<array-key, mixed>  $value
     */
    private static function object(array $value): string
    {
        $keys = array_map('strval', array_keys($value));
        $pairs = array_combine($keys, array_values($value));
        ksort($pairs, SORT_STRING);
        $parts = [];
        foreach ($pairs as $key => $item) {
            $parts[] = self::encode((string) $key).':'.self::encode($item);
        }

        return '{'.implode(',', $parts).'}';
    }

    private static function stripDescriptions(mixed $value): mixed
    {
        if ($value instanceof stdClass) {
            $copy = new stdClass;
            foreach ((array) $value as $key => $item) {
                if ($key !== 'description') {
                    $copy->{$key} = self::stripDescriptions($item);
                }
            }

            return $copy;
        }
        if (is_array($value)) {
            $copy = [];
            $list = array_is_list($value);
            foreach ($value as $key => $item) {
                if (! $list && $key === 'description') {
                    continue;
                }
                $copy[$key] = self::stripDescriptions($item);
            }

            if ($list) {
                return array_values($copy);
            }

            return $copy === [] ? new stdClass : $copy;
        }

        return $value;
    }
}
