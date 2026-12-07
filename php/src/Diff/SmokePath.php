<?php

declare(strict_types=1);

namespace Cognate\Diff;

/**
 * The path of a smoke request to a route with parameters (smoke.php): each parameter filled with
 * the value the smoke run found for it (the route key of a bound model's first row, a backed
 * enum's first case, the route key of a resource page's model's first row), or the reason the
 * route gets no smoke request.
 *
 * Needs no Laravel: smoke.php collects the values, this class only builds the path.
 */
final class SmokePath
{
    /**
     * @param string $uri the route's URI as Laravel keeps it (`notes/{note}/{page?}`; Laravel has
     *                    already moved a `{post:slug}` binding field out of it)
     * @param array<string, string> $values a value per parameter name
     * @param array<string, string> $wheres the route's `where()` constraints
     * @param array<string, string> $problems why a parameter has no value, when the smoke run
     *                                        knows (its model's table is missing, it has no row):
     *                                        that is the reason given for the parameter
     * @return array{0: string|null, 1: string|null} [path, reason]: the path, or why there is none
     */
    public static function build(string $uri, array $values, array $wheres = [], array $problems = []): array
    {
        $segments = explode('/', trim($uri, '/'));
        $out = [];
        $omitted = null;
        foreach ($segments as $segment) {
            $failed = null;
            $omit = false;
            $filled = preg_replace_callback('/\{(\w+)(\?)?\}/', static function (array $m) use ($values, $wheres, $problems, &$failed, &$omit): string {
                $name = $m[1];
                $optional = ($m[2] ?? '') === '?';
                if (! array_key_exists($name, $values)) {
                    if ($optional) {
                        $omit = true;

                        return '';
                    }
                    $failed ??= $problems[$name] ?? 'no value for {'.$name.'}: it is neither bound to a model, nor a backed enum, nor a resource page\'s record, nor looked up in a model\'s table by the action';

                    return '';
                }
                $value = $values[$name];
                if ($value === '') {
                    $failed ??= '{'.$name.'} would be empty';

                    return '';
                }
                $where = $wheres[$name] ?? null;
                if (is_string($where) && @preg_match('#^(?:'.str_replace('#', '\\#', $where).')$#su', $value) !== 1) {
                    $failed ??= '{'.$name.'} = '.json_encode($value).' does not match its where() constraint '.$where;

                    return '';
                }

                return rawurlencode($value);
            }, $segment);
            if ($failed !== null) {
                return [null, $failed];
            }
            if ($omit) {
                // An optional parameter left out: only at the end of the URI, as Laravel allows.
                if ($filled !== '') {
                    return [null, 'an optional parameter without a value shares its segment with other text: '.$segment];
                }
                $omitted ??= $segment;

                continue;
            }
            if ($omitted !== null) {
                return [null, 'an optional parameter without a value comes before '.$segment];
            }
            $out[] = $filled;
        }

        return ['/'.implode('/', $out), null];
    }
}
