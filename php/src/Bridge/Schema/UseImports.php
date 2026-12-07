<?php

declare(strict_types=1);

namespace Cognate\Bridge\Schema;

use PhpToken;
use ReflectionClass;

/**
 * Resolves class names written in PHPDoc the way PHP resolves them in code: fully qualified
 * (`\App\Models\Post`), imported with `use` (including `as` aliases and group imports), or
 * relative to the class's namespace.
 */
final class UseImports
{
    /** @var array<string, array<string, string>> file => lowercase alias => class */
    private static array $cache = [];

    public static function resolve(string $name, ReflectionClass $context): string
    {
        if (str_starts_with($name, '\\')) {
            return ltrim($name, '\\');
        }

        $imports = self::imports($context);
        $parts = explode('\\', $name, 2);
        $first = strtolower($parts[0]);
        if (isset($imports[$first])) {
            return isset($parts[1]) ? $imports[$first].'\\'.$parts[1] : $imports[$first];
        }

        $namespace = $context->getNamespaceName();

        return $namespace === '' ? $name : $namespace.'\\'.$name;
    }

    /**
     * @return array<string, string>
     */
    private static function imports(ReflectionClass $context): array
    {
        $file = $context->getFileName();
        if ($file === false) {
            return [];
        }
        if (isset(self::$cache[$file])) {
            return self::$cache[$file];
        }

        $source = @file_get_contents($file);
        $imports = [];
        if (is_string($source)) {
            $imports = self::parse($source);
        }

        return self::$cache[$file] = $imports;
    }

    /**
     * Class imports at namespace level (`use function` and `use const` are skipped; trait `use`
     * inside a class body is skipped too).
     *
     * @return array<string, string>
     */
    public static function parse(string $source): array
    {
        $imports = [];
        $tokens = array_values(array_filter(
            PhpToken::tokenize($source),
            static fn (PhpToken $token) => ! $token->is([T_WHITESPACE, T_COMMENT, T_DOC_COMMENT]),
        ));
        $depth = 0;
        $count = count($tokens);

        for ($i = 0; $i < $count; $i++) {
            $token = $tokens[$i];
            if ($token->text === '{' || $token->is([T_CURLY_OPEN, T_DOLLAR_OPEN_CURLY_BRACES])) {
                $depth++;
                continue;
            }
            if ($token->text === '}') {
                $depth--;
                continue;
            }
            if ($depth > 0 || ! $token->is(T_USE)) {
                continue;
            }
            $next = $tokens[$i + 1] ?? null;
            if ($next !== null && $next->is([T_FUNCTION, T_CONST])) {
                continue;
            }

            // Collect the statement up to `;`.
            $statement = '';
            for ($j = $i + 1; $j < $count && $tokens[$j]->text !== ';'; $j++) {
                $statement .= $tokens[$j]->is(T_AS) ? ' as ' : $tokens[$j]->text;
            }
            $i = $j;

            if (preg_match('/^(.*)\\\\\{(.*)\}$/s', $statement, $group)) {
                foreach (explode(',', $group[2]) as $member) {
                    self::add($imports, $group[1].'\\'.trim($member));
                }
                continue;
            }
            foreach (explode(',', $statement) as $member) {
                self::add($imports, trim($member));
            }
        }

        return $imports;
    }

    /**
     * @param  array<string, string>  $imports
     */
    private static function add(array &$imports, string $clause): void
    {
        $clause = trim($clause);
        if ($clause === '') {
            return;
        }
        $parts = preg_split('/\s+as\s+/i', $clause);
        $class = ltrim(trim($parts[0]), '\\');
        $alias = isset($parts[1]) ? trim($parts[1]) : substr($class, (int) strrpos('\\'.$class, '\\'));
        $imports[strtolower($alias)] = $class;
    }
}
