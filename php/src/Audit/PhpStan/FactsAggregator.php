<?php

declare(strict_types=1);

namespace Cognate\Audit\PhpStan;

use Cognate\Audit\PhpStan\Collector\FunctionCollector;
use Cognate\Audit\PhpStan\Collector\MethodCollector;
use Cognate\Audit\PhpStan\Collector\ModelCollector;
use Cognate\Audit\PhpStan\Collector\ModelNullsafePropertyFetchCollector;
use Cognate\Audit\PhpStan\Collector\ModelPropertyFetchCollector;
use Cognate\Audit\PhpStan\Collector\PropertyCollector;

/**
 * Merges the collectors' rows into the `types` section of `cognate.php-facts/1`.
 *
 * Shared by FactsRule (the normal path) and FactsErrorFormatter (the fallback when
 * PHPStan skipped CollectedDataNode rules because of internal errors).
 */
final class FactsAggregator
{
    public const COLLECTORS = [
        FunctionCollector::class,
        MethodCollector::class,
        PropertyCollector::class,
        ModelCollector::class,
        ModelPropertyFetchCollector::class,
        ModelNullsafePropertyFetchCollector::class,
    ];

    private const COUNTERS = ['functions', 'params', 'params_mixed', 'returns', 'returns_mixed', 'properties', 'properties_mixed'];

    /**
     * @param array<string, array<string, list<mixed>>> $byCollector collector class => file => values
     * @return array{types: array<string, mixed>, models: list<array<string, mixed>>}
     */
    public static function aggregate(string $root, array $byCollector): array
    {
        $root = self::normalizeRoot($root);

        $declarations = [];
        foreach ([FunctionCollector::class, MethodCollector::class, PropertyCollector::class] as $collector) {
            foreach (self::values($byCollector, $collector) as $row) {
                $row['file'] = self::relative($root, (string) $row['file']);
                $key = $row['kind']."\0".$row['file']."\0".$row['line']."\0".$row['name'];
                // A trait member arrives once per using class; keep the first using class by name.
                if (isset($declarations[$key]) && strcmp((string) ($declarations[$key]['context_class'] ?? ''), (string) ($row['context_class'] ?? '')) <= 0) {
                    continue;
                }
                $declarations[$key] = $row;
            }
        }

        $symbols = [];
        $files = [];
        $summary = array_fill_keys(self::COUNTERS, 0) + ['methods' => 0, 'free_functions' => 0];
        foreach ($declarations as $row) {
            $symbol = self::symbol($row);
            $symbols[] = $symbol;
            $file = $symbol['file'];
            $files[$file] ??= ['path' => $file] + array_fill_keys(self::COUNTERS, 0);

            if ($symbol['kind'] === 'property') {
                $delta = ['properties' => 1, 'properties_mixed' => $symbol['mixed'] ? 1 : 0];
            } else {
                $mixedParams = count(array_filter($symbol['params'], static fn (array $p): bool => $p['mixed']));
                $delta = [
                    'functions' => 1,
                    'params' => count($symbol['params']),
                    'params_mixed' => $mixedParams,
                    'returns' => $symbol['return'] !== null ? 1 : 0,
                    'returns_mixed' => $symbol['return'] !== null && $symbol['return_mixed'] ? 1 : 0,
                ];
                $summary[$symbol['kind'] === 'method' ? 'methods' : 'free_functions']++;
            }
            foreach ($delta as $counter => $value) {
                $files[$file][$counter] += $value;
                $summary[$counter] += $value;
            }
        }

        usort($symbols, static fn (array $a, array $b): int => [$a['file'], $a['line'], $a['kind'], $a['name']] <=> [$b['file'], $b['line'], $b['kind'], $b['name']]);
        ksort($files, SORT_STRING);

        $models = [];
        foreach (self::values($byCollector, ModelCollector::class) as $row) {
            $models[$row['class']] = [
                'class' => $row['class'],
                'file' => self::relative($root, (string) $row['file']),
                'line' => $row['line'],
                'abstract' => $row['abstract'],
            ];
        }
        ksort($models, SORT_STRING);

        $modelProperties = self::modelProperties($root, array_merge(
            self::values($byCollector, ModelPropertyFetchCollector::class),
            self::values($byCollector, ModelNullsafePropertyFetchCollector::class),
        ));

        $summary['files'] = count($files);
        $summary['models'] = count($models);
        $summary['model_properties'] = count($modelProperties);
        $summary['model_properties_mixed'] = count(array_filter($modelProperties, static fn (array $p): bool => $p['mixed']));
        $summary['model_properties_unknown'] = count(array_filter($modelProperties, static fn (array $p): bool => ! $p['known']));

        return [
            'types' => [
                'summary' => $summary,
                'files' => array_values($files),
                'symbols' => $symbols,
                'model_properties' => $modelProperties,
            ],
            'models' => array_values($models),
        ];
    }

    /**
     * @param array<string, mixed> $row
     * @return array<string, mixed>
     */
    private static function symbol(array $row): array
    {
        $symbol = [
            'kind' => $row['kind'],
            'class' => $row['class'],
            'name' => $row['name'],
            'file' => $row['file'],
            'line' => $row['line'],
        ];

        foreach (['visibility', 'static', 'abstract', 'readonly', 'promoted', 'in_trait'] as $flag) {
            if (array_key_exists($flag, $row)) {
                $symbol[$flag] = $row[$flag];
            }
        }
        if (($row['in_trait'] ?? false) === true) {
            $symbol['context_class'] = $row['context_class'];
        }

        if ($row['kind'] === 'property') {
            // Every symbol carries the contract's `params` and `return`; a property has neither,
            // its type is in `type`.
            $symbol['params'] = [];
            $symbol['return'] = null;
            foreach (['type', 'native', 'phpdoc', 'mixed', 'mixed_kind', 'native_type'] as $field) {
                $symbol[$field] = $row[$field];
            }

            return $symbol;
        }

        $symbol['params'] = $row['params'];
        $return = $row['return'];
        $symbol['return'] = $return['type'] ?? null;
        $symbol['return_native'] = $return['native'] ?? null;
        $symbol['return_phpdoc'] = $return['phpdoc'] ?? null;
        $symbol['return_mixed'] = $return['mixed'] ?? null;
        $symbol['return_mixed_kind'] = $return['mixed_kind'] ?? null;
        $symbol['return_native_type'] = $return['native_type'] ?? null;

        return $symbol;
    }

    /**
     * @param list<mixed> $rows
     * @return list<array<string, mixed>>
     */
    private static function modelProperties(string $root, array $rows): array
    {
        $byMember = [];
        foreach ($rows as $row) {
            $file = self::relative($root, (string) $row['file']);
            $key = $row['class']."\0".$row['name'];
            $entry = $byMember[$key] ?? [
                'class' => $row['class'],
                'name' => $row['name'],
                'candidates' => [],
                'accesses' => 0,
                'first' => ['file' => $file, 'line' => $row['line']],
            ];
            $entry['accesses']++;
            $entry['candidates'][($row['known'] ? '0' : '1').$row['type']] = $row;
            if ([$file, $row['line']] < [$entry['first']['file'], $entry['first']['line']]) {
                $entry['first'] = ['file' => $file, 'line' => $row['line']];
            }
            $byMember[$key] = $entry;
        }
        ksort($byMember, SORT_STRING);

        $result = [];
        foreach ($byMember as $entry) {
            ksort($entry['candidates'], SORT_STRING);
            $chosen = reset($entry['candidates']);
            $property = [
                'class' => $entry['class'],
                'name' => $entry['name'],
                'type' => $chosen['type'],
                'known' => $chosen['known'],
                'mixed' => $chosen['mixed'],
                'mixed_kind' => $chosen['mixed_kind'],
                'accesses' => $entry['accesses'],
                'first' => $entry['first'],
            ];
            $types = array_values(array_unique(array_map(static fn (array $c): string => $c['type'], $entry['candidates'])));
            if (count($types) > 1) {
                sort($types, SORT_STRING);
                $property['types'] = $types;
            }
            $result[] = $property;
        }

        return $result;
    }

    /**
     * @param array<string, array<string, list<mixed>>> $byCollector
     * @return list<array<string, mixed>>
     */
    private static function values(array $byCollector, string $collector): array
    {
        $values = [];
        foreach ($byCollector[$collector] ?? [] as $fileValues) {
            foreach ($fileValues as $value) {
                if (! is_array($value)) {
                    continue;
                }
                // Property fetch collectors return a list of rows per node.
                if (array_is_list($value)) {
                    foreach ($value as $row) {
                        if (is_array($row)) {
                            $values[] = $row;
                        }
                    }
                } else {
                    $values[] = $value;
                }
            }
        }

        return $values;
    }

    private static function normalizeRoot(string $root): string
    {
        $real = realpath($root);

        return rtrim(str_replace('\\', '/', $real !== false ? $real : $root), '/');
    }

    public static function relative(string $root, string $path): string
    {
        $path = str_replace('\\', '/', $path);
        $real = realpath($path);
        if ($real !== false) {
            $path = str_replace('\\', '/', $real);
        }
        $root = rtrim(str_replace('\\', '/', $root), '/');

        return str_starts_with($path, $root.'/') ? substr($path, strlen($root) + 1) : $path;
    }
}
