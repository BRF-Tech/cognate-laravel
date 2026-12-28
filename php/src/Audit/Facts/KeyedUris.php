<?php

declare(strict_types=1);

namespace Cognate\Audit\Facts;

/**
 * The parts of the routes' paths a package computes from APP_KEY. The facts are read with a throwaway
 * key, so such a path isn't the running app's. The same routes read with a second key show which
 * parts those are, and the facts have a placeholder there.
 *
 * `@livewire_key@` is Livewire's (its EndpointResolver: 8 hex digits). The generated apps, the
 * connector and the PHP app compute it from their own key when they start. `@app_key@` is any other:
 * the generated app takes any value there and leaves the decision to PHP's router.
 */
final class KeyedUris
{
    public const LIVEWIRE = '@livewire_key@';

    public const OTHER = '@app_key@';

    /**
     * What to write for each path that has such a part, and what to warn of.
     *
     * @param  list<object>  $first  route-wheres.php's routes, read with the first key
     * @param  list<object>  $second  the same routes, read with the second key
     * @return array{array<string, string>, list<string>}
     */
    public static function written(array $first, array $second, string $firstKey, string $secondKey): array
    {
        $written = [];
        $warnings = [];
        $compared = count($first) === count($second);
        if (! $compared) {
            $warnings[] = 'reading the routes with a second app key gave '.count($second).' routes, not '.count($first).': a path computed from the app key in another way than Livewire\'s may be wrong in the facts';
        }
        foreach ($first as $at => $route) {
            foreach (['uri', 'listed_uri'] as $field) {
                $uri = $route->{$field} ?? null;
                if (! is_string($uri)) {
                    continue;
                }
                $other = $compared ? ($second[$at]->{$field} ?? null) : null;
                $text = self::livewire($uri, $firstKey);
                if (is_string($other)) {
                    $text = self::common($text, self::livewire($other, $secondKey));
                }
                if ($text === null) {
                    $warnings[] = 'the path '.$uri.' is another with each app key, and its parts can\'t be told apart';
                } elseif ($text !== $uri) {
                    $written[$uri] = $text;
                    if (str_contains($text, self::OTHER)) {
                        $warnings[] = 'a part of the path '.$text.' is another with each app key, in a way Cognate doesn\'t know: the generated app takes any value there, and PHP\'s router decides';
                    }
                }
            }
        }

        return [$written, array_values(array_unique($warnings))];
    }

    private static function livewire(string $uri, string $key): string
    {
        return str_replace('livewire-'.substr(hash('sha256', $key.'livewire-endpoint'), 0, 8), 'livewire-'.self::LIVEWIRE, $uri);
    }

    /** The two paths as one, with OTHER where their segments differ. */
    private static function common(string $a, string $b): ?string
    {
        if ($a === $b) {
            return $a;
        }
        $left = explode('/', $a);
        $right = explode('/', $b);
        if (count($left) !== count($right)) {
            return null;
        }
        foreach ($left as $i => $segment) {
            if ($segment === $right[$i]) {
                continue;
            }
            // Whole words only: two values may begin or end alike by chance.
            $words = preg_split('/([^A-Za-z0-9]+)/', $segment, -1, PREG_SPLIT_DELIM_CAPTURE) ?: [];
            $others = preg_split('/([^A-Za-z0-9]+)/', $right[$i], -1, PREG_SPLIT_DELIM_CAPTURE) ?: [];
            if (count($words) !== count($others)) {
                $left[$i] = self::OTHER;

                continue;
            }
            foreach ($words as $j => $word) {
                if ($word !== $others[$j]) {
                    $words[$j] = self::OTHER;
                }
            }
            $left[$i] = implode('', $words);
        }

        return implode('/', $left);
    }
}
