<?php

declare(strict_types=1);

namespace Cognate\Diff;

/**
 * Where a route action looks a plain route parameter up (smoke.php): `{id}` passed to
 * `Order::find($id)`, `findOrFail()`, `findOr()`, `whereKey()`, or `{code}` passed to
 * `Order::where('code', $code)`, `Order::query()->...->where('code', '=', $code)` and
 * `firstWhere()`. A parameter the action hands to one of its class's own methods
 * (`$this->render($request, $code)`) is followed into that method, by position.
 *
 * Read from the action's source text, not run: the smoke run then takes the value from the
 * table of the model found here. Needs no Laravel (the class names are only resolved against the
 * file's `namespace` and `use` lines).
 */
final class SmokeSource
{
    private const FIND = ['find', 'findOrFail', 'findOr', 'whereKey'];

    private const WHERE = ['where', 'firstWhere'];

    /**
     * The lookups of `$var` in a function's body, following `$this->method(...)` calls into the
     * same class, `$depth` levels deep.
     *
     * @return list<array{class: string, column: string|null, at: string}> `column` null: the key
     */
    public static function lookups(\ReflectionFunctionAbstract $function, string $var, int $depth = 2): array
    {
        $file = $function->getFileName();
        if (! is_string($file) || ! is_file($file)) {
            return [];
        }
        $text = (string) file_get_contents($file);
        $lines = explode("\n", $text);
        $start = max(1, (int) $function->getStartLine());
        $end = max($start, (int) $function->getEndLine());
        $body = implode("\n", array_slice($lines, $start - 1, $end - $start + 1));
        [$namespace, $uses] = self::imports($text);
        $self = $function instanceof \ReflectionMethod ? $function->getDeclaringClass()->getName() : null;
        $resolve = static fn (string $name): string => self::resolve($name, $namespace, $uses, $self);
        $found = [];
        foreach (self::scan($body, $var) as $hit) {
            $found[] = ['class' => $resolve($hit['name']), 'column' => $hit['column'], 'at' => basename($file).':'.($start + $hit['line'] - 1)];
        }
        if ($depth > 0 && $function instanceof \ReflectionMethod) {
            $class = $function->getDeclaringClass();
            foreach (self::delegations($body, $var) as [$method, $index]) {
                if (! $class->hasMethod($method)) {
                    continue;
                }
                $callee = $class->getMethod($method);
                $parameter = $callee->getParameters()[$index] ?? null;
                if ($parameter === null || $callee->getName() === $function->getName()) {
                    continue;
                }
                foreach (self::lookups($callee, $parameter->getName(), $depth - 1) as $hit) {
                    $found[] = $hit;
                }
            }
        }

        return $found;
    }

    /**
     * The lookups of `$var` in a piece of source: the class as written, the column (`null` for
     * the key) and the line within the piece (1-based).
     *
     * @return list<array{name: string, column: string|null, line: int}>
     */
    public static function scan(string $source, string $var): array
    {
        $var = preg_quote($var, '/');
        $methods = implode('|', [...self::FIND, ...self::WHERE]);
        // `Model::` then, optionally, `query()`/`on(..)` and other chained calls (no `;` between),
        // then the lookup with the variable as the key or as the value of `'column'` (`'='`).
        $pattern = '/(?<![\w\\\\$>])(\\\\?[A-Z][A-Za-z0-9_]*(?:\\\\[A-Za-z0-9_]+)*|self|static)\s*::\s*(?:[A-Za-z_]\w*\s*\([^;]*?\)\s*->\s*)*?('.$methods.')\s*\(\s*(?:([\'"])([A-Za-z0-9_.]+)\3\s*,\s*(?:([\'"])=\5\s*,\s*)?)?\$'.$var.'\b/s';
        $hits = [];
        if (preg_match_all($pattern, $source, $matches, PREG_SET_ORDER | PREG_OFFSET_CAPTURE) === false) {
            return [];
        }
        foreach ($matches as $m) {
            $method = $m[2][0];
            $column = isset($m[4]) && $m[4][1] >= 0 && $m[4][0] !== '' ? $m[4][0] : null;
            if (in_array($method, self::FIND, true) && $column !== null) {
                continue;
            }
            if (in_array($method, self::WHERE, true) && $column === null) {
                continue;
            }
            if ($column !== null && str_contains($column, '.')) {
                // `table.column`: the column of that table.
                $column = substr($column, (int) strrpos($column, '.') + 1);
            }
            $hits[] = ['name' => $m[1][0], 'column' => $column, 'line' => substr_count(substr($source, 0, $m[0][1]), "\n") + 1];
        }

        return $hits;
    }

    /**
     * `$this->method(..., $var, ...)` calls: the method and the position `$var` is passed at.
     *
     * @return list<array{0: string, 1: int}>
     */
    public static function delegations(string $source, string $var): array
    {
        $out = [];
        if (preg_match_all('/\$this\s*->\s*([A-Za-z_]\w*)\s*\(/', $source, $matches, PREG_OFFSET_CAPTURE) === false) {
            return [];
        }
        foreach ($matches[1] as $i => [$method, $offset]) {
            $open = $matches[0][$i][1] + strlen($matches[0][$i][0]);
            foreach (self::arguments($source, $open) as $position => $argument) {
                if ($argument === '$'.$var) {
                    $out[] = [$method, $position];
                }
            }
        }

        return $out;
    }

    /**
     * The top-level arguments of a call whose `(` ends just before `$at`, trimmed.
     *
     * @return list<string>
     */
    private static function arguments(string $source, int $at): array
    {
        $args = [];
        $depth = 0;
        $current = '';
        $quote = null;
        for ($i = $at, $n = strlen($source); $i < $n; $i++) {
            $c = $source[$i];
            if ($quote !== null) {
                $current .= $c;
                if ($c === '\\') {
                    $current .= $source[++$i] ?? '';
                } elseif ($c === $quote) {
                    $quote = null;
                }

                continue;
            }
            if ($c === '\'' || $c === '"') {
                $quote = $c;
                $current .= $c;
            } elseif ($c === '(' || $c === '[' || $c === '{') {
                $depth++;
                $current .= $c;
            } elseif ($c === ')' || $c === ']' || $c === '}') {
                if ($depth === 0) {
                    if (trim($current) !== '') {
                        $args[] = trim($current);
                    }

                    return $args;
                }
                $depth--;
                $current .= $c;
            } elseif ($c === ',' && $depth === 0) {
                $args[] = trim($current);
                $current = '';
            } else {
                $current .= $c;
            }
        }

        return $args;
    }

    /**
     * The file's namespace and its `use` imports (alias => class).
     *
     * @return array{0: string, 1: array<string, string>}
     */
    public static function imports(string $text): array
    {
        $namespace = preg_match('/^\s*namespace\s+([A-Za-z0-9_\\\\]+)\s*;/m', $text, $m) === 1 ? $m[1] : '';
        $uses = [];
        if (preg_match_all('/^\s*use\s+([A-Za-z0-9_\\\\]+)(?:\s+as\s+([A-Za-z0-9_]+))?\s*;/m', $text, $all, PREG_SET_ORDER) !== false) {
            foreach ($all as $u) {
                $class = ltrim($u[1], '\\');
                $alias = $u[2] ?? '';
                $uses[$alias !== '' ? $alias : (string) substr((string) strrchr('\\'.$class, '\\'), 1)] = $class;
            }
        }

        return [$namespace, $uses];
    }

    /** A class name as written in a file, made fully qualified. */
    public static function resolve(string $name, string $namespace, array $uses, ?string $self): string
    {
        if ($name === 'self' || $name === 'static') {
            return (string) $self;
        }
        if (str_starts_with($name, '\\')) {
            return ltrim($name, '\\');
        }
        $first = explode('\\', $name)[0];
        if (isset($uses[$first])) {
            return $uses[$first].substr($name, strlen($first));
        }

        return ($namespace !== '' ? $namespace.'\\' : '').$name;
    }
}
