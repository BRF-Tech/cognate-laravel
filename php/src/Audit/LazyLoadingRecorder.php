<?php

declare(strict_types=1);

namespace Cognate\Audit;

/**
 * Records Eloquent lazy loading instead of failing on it.
 *
 * Laravel Rust never lazy-loads a relation (an unloaded relation panics), so every
 * place where the PHP app relies on lazy loading needs an explicit eager load after
 * conversion. Run the app's test suite with `COGNATE_LAZY_LOADING_LOG=/path/to/file.jsonl`
 * and this recorder turns on `Model::preventLazyLoading()` with a handler that appends
 * one JSON line per violation (model, relation, call site) and lets the relation load,
 * so the tests behave as before.
 *
 * Laravel only reports a violation for a model that was loaded together with other
 * models (the N+1 case); a lazy load on a model fetched on its own is not reported.
 */
final class LazyLoadingRecorder
{
    public const ENV = 'COGNATE_LAZY_LOADING_LOG';

    private const MODEL = 'Illuminate\\Database\\Eloquent\\Model';

    private static int|false|null $markedProcess = null;

    /**
     * Starts recording when COGNATE_LAZY_LOADING_LOG names a file; does nothing otherwise.
     */
    public static function registerFromEnvironment(?string $basePath = null): bool
    {
        $logFile = getenv(self::ENV);
        if (! is_string($logFile) || $logFile === '') {
            $logFile = $_SERVER[self::ENV] ?? $_ENV[self::ENV] ?? null;
        }
        if (! is_string($logFile) || $logFile === '') {
            return false;
        }

        self::register($logFile, $basePath);

        return true;
    }

    public static function register(string $logFile, ?string $basePath = null): void
    {
        // One marker line per process, so an empty result can be told apart from a recorder that never ran.
        if (self::$markedProcess !== getmypid()) {
            self::$markedProcess = getmypid();
            file_put_contents($logFile, json_encode(['event' => 'recording', 'pid' => getmypid()])."\n", FILE_APPEND | LOCK_EX);
        }

        $model = self::MODEL;
        $model::preventLazyLoading(true);
        $model::handleLazyLoadingViolationUsing(static function (object $model, string $relation) use ($logFile, $basePath): void {
            [$file, $line] = self::callSite($basePath);
            $record = [
                'model' => $model::class,
                'relation' => $relation,
                'file' => $file,
                'line' => $line,
            ];
            file_put_contents($logFile, json_encode($record, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE)."\n", FILE_APPEND | LOCK_EX);
        });
    }

    /**
     * Folds a log into the `lazy_loading.violations` list of `cognate.php-facts/1`:
     * one entry per model and relation, with a count and the call sites.
     *
     * @return array{violations: list<array<string, mixed>>, lines: int, invalid_lines: int, recording_processes: int}
     */
    public static function summarize(string $logFile): array
    {
        $handle = @fopen($logFile, 'rb');
        if ($handle === false) {
            return ['violations' => [], 'lines' => 0, 'invalid_lines' => 0, 'recording_processes' => 0];
        }

        $groups = [];
        $lines = 0;
        $invalid = 0;
        $processes = [];
        while (($line = fgets($handle)) !== false) {
            $line = trim($line);
            if ($line === '') {
                continue;
            }
            $record = json_decode($line, true);
            if (is_array($record) && ($record['event'] ?? null) === 'recording') {
                $processes[(string) ($record['pid'] ?? '')] = true;

                continue;
            }
            $lines++;
            if (! is_array($record) || ! is_string($record['model'] ?? null) || ! is_string($record['relation'] ?? null)) {
                $invalid++;

                continue;
            }

            $key = $record['model']."\0".$record['relation'];
            $groups[$key] ??= ['model' => $record['model'], 'relation' => $record['relation'], 'count' => 0, 'sites' => []];
            $groups[$key]['count']++;

            $file = is_string($record['file'] ?? null) ? $record['file'] : null;
            $siteLine = is_int($record['line'] ?? null) ? $record['line'] : null;
            $siteKey = ($file ?? '')."\0".($siteLine ?? '');
            $groups[$key]['sites'][$siteKey] ??= ['file' => $file, 'line' => $siteLine, 'count' => 0];
            $groups[$key]['sites'][$siteKey]['count']++;
        }
        fclose($handle);

        ksort($groups, SORT_STRING);
        $violations = [];
        foreach ($groups as $group) {
            ksort($group['sites'], SORT_STRING);
            $group['sites'] = array_values($group['sites']);
            $violations[] = $group;
        }

        return ['violations' => $violations, 'lines' => $lines, 'invalid_lines' => $invalid, 'recording_processes' => count($processes)];
    }

    /**
     * The first frame outside vendor/ and outside this file: the code that touched the relation.
     *
     * @return array{0: ?string, 1: ?int}
     */
    private static function callSite(?string $basePath): array
    {
        $self = str_replace('\\', '/', __FILE__);
        $base = $basePath !== null ? rtrim(str_replace('\\', '/', $basePath), '/').'/' : null;

        foreach (debug_backtrace(DEBUG_BACKTRACE_IGNORE_ARGS) as $frame) {
            if (! isset($frame['file'])) {
                continue;
            }
            $file = str_replace('\\', '/', $frame['file']);
            if ($file === $self) {
                continue;
            }
            if ($base !== null && str_starts_with($file, $base)) {
                $relative = substr($file, strlen($base));
                if (str_starts_with($relative, 'vendor/')) {
                    continue;
                }

                return [$relative, $frame['line'] ?? null];
            }
            if (str_contains($file, '/vendor/')) {
                continue;
            }

            return [$file, $frame['line'] ?? null];
        }

        return [null, null];
    }
}
