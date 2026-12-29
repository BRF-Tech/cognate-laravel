<?php

declare(strict_types=1);

namespace Cognate\Audit\Facts;

/**
 * The hashes of the files the facts were taken from (`sources` in the facts), by which
 * `cargo cognate generate` sees that the app has changed since.
 *
 * Paths are relative to the app, and a file's CRLF line ends count as LF: the same source checked
 * out on another machine has the same hashes. `.env` files are never read.
 */
final class Sources
{
    /**
     * The generators write this file and the guide has it copied into the app after the facts were
     * taken. It changes nothing the facts say of the app's own routes.
     */
    public const OWN = 'config/cognate-bridge.php';

    /** What Composer installs, and which packages' providers Laravel finds. */
    private const COMPOSER = ['composer.json', 'composer.lock'];

    /** PHP runs these to start the app, unless a cache of them stands in for them. */
    private const STARTED = ['bootstrap', 'config', 'routes'];

    /**
     * @param list<string> $read the app's files the facts depend on (source-files.php)
     * @param list<string> $roots the directories and files of the app's own code
     * @return array{roots: list<string>, read: array<string, string>, other: array<string, string>} `read`: the facts
     *         say something of these that nothing else can check; `other`: the rest of the app's
     *         PHP files, and the ones beside a file of `read`; `roots`: where a new file counts
     */
    public static function of(string $app, array $read, array $roots): array
    {
        $known = [];
        $started = [];
        foreach (self::STARTED as $directory) {
            $started = [...$started, ...(is_dir($app.'/'.$directory) ? self::files($app, $directory, true) : [])];
        }
        foreach ([...self::COMPOSER, ...$started, ...$read] as $path) {
            if ($path !== self::OWN && ! str_starts_with(basename($path), '.env') && ($hash = self::hash($app.'/'.$path)) !== null) {
                $known[$path] = $hash;
            }
        }
        // Composer's map has database/seeders and database/factories too.
        $roots = array_values(array_filter($roots, static fn (string $path): bool => ! self::leftOut($path)));
        $other = [];
        $candidates = [];
        foreach ($roots as $path) {
            $candidates = [...$candidates, ...(is_dir($app.'/'.$path) ? self::files($app, $path, true) : [$path])];
        }
        foreach (array_unique(array_map(dirname(...), array_keys($known))) as $directory) {
            if ($directory !== '.') {
                $candidates = [...$candidates, ...self::files($app, $directory, false)];
            }
        }
        foreach ($candidates as $path) {
            if (! isset($known[$path]) && ! isset($other[$path]) && $path !== self::OWN && ($hash = self::hash($app.'/'.$path)) !== null) {
                $other[$path] = $hash;
            }
        }
        ksort($known, SORT_STRING);
        ksort($other, SORT_STRING);

        $roots = array_values(array_filter($roots, static fn (string $path): bool => is_dir($app.'/'.$path)));

        return ['roots' => $roots, 'read' => $known, 'other' => $other];
    }

    /** No directory of the app's own code (`left_out` in the generators' sources.rs). */
    private static function leftOut(string $path): bool
    {
        return preg_match('#^(vendor|storage|node_modules|database|bootstrap/cache)(/|$)|(^|/)[Tt]ests?(/|$)#', $path) === 1;
    }

    public static function hash(string $file): ?string
    {
        $contents = is_file($file) ? file_get_contents($file) : false;

        return $contents === false ? null : hash('sha256', str_replace("\r\n", "\n", $contents));
    }

    /**
     * @return list<string> the PHP files of a directory of the app, no templates
     */
    private static function files(string $app, string $directory, bool $deep): array
    {
        $found = [];
        foreach (scandir($app.'/'.$directory) ?: [] as $name) {
            $path = $directory === '.' ? $name : $directory.'/'.$name;
            if ($name[0] === '.' || ($deep && self::leftOut($path))) {
                continue;
            }
            if (is_dir($app.'/'.$path)) {
                if ($deep && ! is_link($app.'/'.$path)) {
                    $found = [...$found, ...self::files($app, $path, true)];
                }
            } elseif (str_ends_with($name, '.php') && ! str_ends_with($name, '.blade.php')) {
                $found[] = $path;
            }
        }

        return $found;
    }
}
