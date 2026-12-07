<?php

declare(strict_types=1);

namespace Cognate\Bridge\Schema;

/**
 * Reads the PHPDoc types the bridge needs: `@param`, `@return` and `@var`, with the `phpstan-`
 * and `psalm-` variants taking precedence. Understands the subset that describes plain data:
 * scalars, class names, `?T`, `T|null`, `list<T>`, `non-empty-list<T>`, `T[]`,
 * `array<string, T>`, `array<int, T>` and `array<T>`. Anything else (shapes, literals,
 * conditional types, generics of other classes) is returned as `unsupported`, and the type
 * mapper turns that into a SchemaException with the offending text.
 *
 * A parsed type is an array:
 * - `['kind' => 'name', 'name' => string]`
 * - `['kind' => 'list', 'item' => type]`
 * - `['kind' => 'map', 'key' => type|null, 'value' => type]`
 * - `['kind' => 'union', 'types' => list<type>]`
 * - `['kind' => 'unsupported', 'text' => string]`
 */
final class DocTypes
{
    /**
     * @return array<string, string> parameter name (without `$`) => type text
     */
    public static function params(string|false $doc): array
    {
        return self::tagged($doc, 'param', true);
    }

    public static function returnType(string|false $doc): ?string
    {
        return self::tagged($doc, 'return', false)[''] ?? null;
    }

    public static function varType(string|false $doc): ?string
    {
        return self::tagged($doc, 'var', false)[''] ?? null;
    }

    /**
     * The first line of the summary, for documentation in generated code.
     */
    public static function summary(string|false $doc): ?string
    {
        if ($doc === false) {
            return null;
        }
        foreach (preg_split('/\R/', $doc) ?: [] as $line) {
            $line = trim(preg_replace('#^\s*(/\*\*|\*/|\*)#', '', $line) ?? '');
            if ($line === '' || str_starts_with($line, '/')) {
                continue;
            }
            if (str_starts_with($line, '@')) {
                return null;
            }

            return $line;
        }

        return null;
    }

    /**
     * @return array<string, string>
     */
    private static function tagged(string|false $doc, string $tag, bool $named): array
    {
        if ($doc === false || $doc === '') {
            return [];
        }

        $found = [];
        $rank = [];
        $body = preg_replace('#^\s*/\*\*|\*/\s*$#', '', $doc) ?? '';
        $body = preg_replace('#^\s*\*\s?#m', '', $body) ?? '';

        if (! preg_match_all('/@((?:phpstan-|psalm-)?)'.$tag.'\b/', $body, $matches, PREG_OFFSET_CAPTURE)) {
            return [];
        }

        foreach ($matches[0] as $index => [$text, $offset]) {
            $prefix = $matches[1][$index][0];
            $position = $offset + strlen($text);
            $type = self::readType($body, $position);
            if ($type === null) {
                continue;
            }
            $name = '';
            if ($named) {
                if (! preg_match('/\G\s*(?:\.\.\.)?&?\$([A-Za-z_][A-Za-z0-9_]*)/', $body, $nameMatch, 0, $position)) {
                    continue;
                }
                $name = $nameMatch[1];
            }
            $priority = $prefix === '' ? 0 : 1;
            if (! isset($rank[$name]) || $priority > $rank[$name]) {
                $found[$name] = $type;
                $rank[$name] = $priority;
            }
        }

        return $found;
    }

    /**
     * Reads one type expression starting at `$position`; brackets may contain spaces.
     */
    private static function readType(string $body, int &$position): ?string
    {
        $length = strlen($body);
        while ($position < $length && ($body[$position] === ' ' || $body[$position] === "\t")) {
            $position++;
        }
        $start = $position;
        $depth = 0;
        while ($position < $length) {
            $char = $body[$position];
            if ($char === '<' || $char === '{' || $char === '(') {
                $depth++;
            } elseif ($char === '>' || $char === '}' || $char === ')') {
                $depth--;
            } elseif (($char === ' ' || $char === "\t" || $char === "\n" || $char === "\r") && $depth <= 0) {
                break;
            }
            $position++;
        }
        $type = trim(substr($body, $start, $position - $start));

        return $type === '' || str_starts_with($type, '$') ? null : $type;
    }

    /**
     * @return array<string, mixed>
     */
    public static function parse(string $text): array
    {
        $tokens = self::tokenize($text);
        if ($tokens === null) {
            return ['kind' => 'unsupported', 'text' => $text];
        }
        $position = 0;
        $type = self::parseUnion($tokens, $position);
        if ($type === null || $position !== count($tokens)) {
            return ['kind' => 'unsupported', 'text' => $text];
        }

        return $type;
    }

    /**
     * @return list<string>|null
     */
    private static function tokenize(string $text): ?array
    {
        $tokens = [];
        $offset = 0;
        $length = strlen($text);
        while ($offset < $length) {
            if (! preg_match('/\G\s*([\\\\A-Za-z_][\\\\A-Za-z0-9_\-]*|[<>,|?\[\](){}:&])\s*/', $text, $match, 0, $offset)) {
                return null;
            }
            $tokens[] = $match[1];
            $offset += strlen($match[0]);
        }

        return $tokens === [] ? null : $tokens;
    }

    /**
     * @param  list<string>  $tokens
     * @return array<string, mixed>|null
     */
    private static function parseUnion(array $tokens, int &$position): ?array
    {
        $types = [];
        do {
            $type = self::parseAtom($tokens, $position);
            if ($type === null) {
                return null;
            }
            $types[] = $type;
            $more = ($tokens[$position] ?? null) === '|';
            if ($more) {
                $position++;
            }
        } while ($more);

        return count($types) === 1 ? $types[0] : ['kind' => 'union', 'types' => $types];
    }

    /**
     * @param  list<string>  $tokens
     * @return array<string, mixed>|null
     */
    private static function parseAtom(array $tokens, int &$position): ?array
    {
        $token = $tokens[$position] ?? null;
        if ($token === null) {
            return null;
        }

        if ($token === '?') {
            $position++;
            $inner = self::parseAtom($tokens, $position);

            return $inner === null ? null : ['kind' => 'union', 'types' => [$inner, ['kind' => 'name', 'name' => 'null']]];
        }

        if ($token === '(') {
            $position++;
            $inner = self::parseUnion($tokens, $position);
            if ($inner === null || ($tokens[$position] ?? null) !== ')') {
                return null;
            }
            $position++;

            return self::suffixes($tokens, $position, $inner);
        }

        if (! preg_match('/^[\\\\A-Za-z_]/', $token)) {
            return null;
        }
        $position++;
        $lower = strtolower($token);

        if (($tokens[$position] ?? null) === '{') {
            return ['kind' => 'unsupported', 'text' => $token.'{...}'];
        }

        if (($tokens[$position] ?? null) === '<') {
            $position++;
            $arguments = [];
            do {
                $argument = self::parseUnion($tokens, $position);
                if ($argument === null) {
                    return null;
                }
                $arguments[] = $argument;
                $more = ($tokens[$position] ?? null) === ',';
                if ($more) {
                    $position++;
                }
            } while ($more);
            if (($tokens[$position] ?? null) !== '>') {
                return null;
            }
            $position++;

            $type = match (true) {
                in_array($lower, ['list', 'non-empty-list'], true) && count($arguments) === 1 => ['kind' => 'list', 'item' => $arguments[0]],
                in_array($lower, ['array', 'non-empty-array'], true) && count($arguments) === 1 => ['kind' => 'map', 'key' => null, 'value' => $arguments[0]],
                in_array($lower, ['array', 'non-empty-array'], true) && count($arguments) === 2 => ['kind' => 'map', 'key' => $arguments[0], 'value' => $arguments[1]],
                default => ['kind' => 'unsupported', 'text' => $token.'<...>'],
            };

            return self::suffixes($tokens, $position, $type);
        }

        return self::suffixes($tokens, $position, ['kind' => 'name', 'name' => $token]);
    }

    /**
     * @param  list<string>  $tokens
     * @param  array<string, mixed>  $type
     * @return array<string, mixed>
     */
    private static function suffixes(array $tokens, int &$position, array $type): array
    {
        while (($tokens[$position] ?? null) === '[' && ($tokens[$position + 1] ?? null) === ']') {
            $position += 2;
            $type = ['kind' => 'list', 'item' => $type];
        }

        return $type;
    }
}
