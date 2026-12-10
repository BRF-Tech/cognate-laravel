<?php

declare(strict_types=1);

namespace Cognate\Audit\Facts;

use InvalidArgumentException;

/**
 * Command-line options of `cognate-facts`.
 */
final class Options
{
    public const STAGES = ['phpstan', 'migrate', 'route:list', 'model:show', 'lazy_loading'];

    public const USAGE = <<<'TXT'
Usage: cognate-facts <app-dir> [options]

Collects type and framework facts from a Laravel app and writes one
cognate.php-facts/1 JSON file (input for `cargo cognate audit --php-facts`).

By default the app is copied to a work directory and analysed there; the app
directory itself is only read. Larastan and brf-tech/cognate-laravel are added to the
copy with Composer, so the app's own dependency resolution is used.

Options:
  --out <file>             Where to write the JSON (default: php-facts.json)
  --work-dir <dir>         Work directory (default: a directory under the system temp dir)
  --in-place               Analyse <app-dir> directly. It must already require
                           larastan/larastan (^3) and brf-tech/cognate-laravel. Nothing is copied
                           or installed; migrations don't run unless --migrate is given.
  --vendor <mode>          auto (default): composer install, or copy the app's vendor/
                           if that fails. install: composer install only. copy: copy the
                           app's vendor/ (no download of the app's dependencies).
  --vendor-from <dir>      Copy this vendor/ directory instead (another checkout of the same
                           app, installed from the same composer.lock)
  --larastan <constraint>  Larastan version constraint to require (default: ^3.0)
  --level <level>          Also run PHPStan's own rules at this level and count the app's
                           errors (informational). Type inference is the same at every
                           level, so the facts don't change.
  --memory-limit <size>    PHPStan memory limit (default: 4G)
  --migrate / --no-migrate Run the app's migrations on the work copy's empty SQLite
                           database before model:show, and its tenant migrations on a
                           second one (default: on, off with --in-place)
  --lazy-loading-log <f>   Fold an existing lazy-loading log (JSON Lines written by
                           Cognate\Audit\LazyLoadingRecorder) into the facts
  --run-tests[=<command>]  Run the app's test suite in the work copy with lazy-loading
                           recording on. Default command: vendor/bin/pest, vendor/bin/phpunit
                           or `php artisan test`, whichever exists.
  --skip <stages>          Comma-separated stages to skip: phpstan, migrate, route:list,
                           model:show, lazy_loading
  --exclude <pattern>      Extra fnmatch() pattern (relative to the app) not to copy; repeatable
  --php <binary>           PHP binary for every child process (default: the one running this)
  --composer <path>        Composer binary (default: composer or composer.phar on PATH)
  --jobs <n>               Parallel model:show processes (default: 4)
  --timeout <seconds>      Timeout for PHPStan and for the test run (default: 3600)
  --strict                 Exit with 3 when a stage failed (default: 0 once the file is written)
  --quiet                  No progress messages
  --version                Print the version
  --help                   This help

Exit codes: 0 the file was written (stage failures are listed in its `errors`),
1 bad arguments or nothing could be written, 3 with --strict when a stage failed,
4 the facts are incomplete (setup failed, model:show showed none of the app's
models, or every artisan stage failed): the file is written, marked
"status": "incomplete", and the generators refuse it.
TXT;

    public string $app = '';

    public string $out = 'php-facts.json';

    public ?string $workDir = null;

    public bool $inPlace = false;

    public string $vendor = 'auto';

    public ?string $vendorFrom = null;

    public string $larastan = '^3.0';

    public ?string $level = null;

    public string $memoryLimit = '4G';

    public ?bool $migrate = null;

    public ?string $lazyLoadingLog = null;

    /** null: don't run tests; '': the default command; otherwise a shell command. */
    public ?string $runTests = null;

    /** @var list<string> */
    public array $skip = [];

    /** @var list<string> */
    public array $excludes = [];

    public string $php = PHP_BINARY;

    public ?string $composer = null;

    public int $jobs = 4;

    public int $timeout = 3600;

    public bool $strict = false;

    public bool $quiet = false;

    public bool $help = false;

    public bool $version = false;

    /**
     * @param list<string> $argv without the script name
     */
    public static function parse(array $argv): self
    {
        $options = new self();
        $positional = [];
        $withValue = ['--out', '--work-dir', '--vendor', '--vendor-from', '--larastan', '--level', '--memory-limit', '--lazy-loading-log', '--skip', '--exclude', '--php', '--composer', '--jobs', '--timeout'];

        for ($i = 0; $i < count($argv); $i++) {
            $arg = $argv[$i];
            if (! str_starts_with($arg, '--')) {
                $positional[] = $arg;

                continue;
            }

            [$name, $value] = str_contains($arg, '=') ? explode('=', $arg, 2) : [$arg, null];
            if (in_array($name, $withValue, true) && $value === null) {
                if (! isset($argv[$i + 1])) {
                    throw new InvalidArgumentException($name.' needs a value.');
                }
                $value = $argv[++$i];
            }

            match ($name) {
                '--out' => $options->out = (string) $value,
                '--work-dir' => $options->workDir = (string) $value,
                '--in-place' => $options->inPlace = true,
                '--vendor' => $options->vendor = self::oneOf((string) $value, ['auto', 'install', 'copy'], $name),
                '--vendor-from' => $options->vendorFrom = (string) $value,
                '--larastan' => $options->larastan = (string) $value,
                '--level' => $options->level = self::level((string) $value),
                '--memory-limit' => $options->memoryLimit = (string) $value,
                '--migrate' => $options->migrate = true,
                '--no-migrate' => $options->migrate = false,
                '--lazy-loading-log' => $options->lazyLoadingLog = (string) $value,
                '--run-tests' => $options->runTests = $value ?? '',
                '--skip' => $options->skip = self::stages((string) $value),
                '--exclude' => $options->excludes[] = (string) $value,
                '--php' => $options->php = (string) $value,
                '--composer' => $options->composer = (string) $value,
                '--jobs' => $options->jobs = max(1, (int) $value),
                '--timeout' => $options->timeout = max(1, (int) $value),
                '--strict' => $options->strict = true,
                '--quiet' => $options->quiet = true,
                '--help' => $options->help = true,
                '--version' => $options->version = true,
                default => throw new InvalidArgumentException('Unknown option '.$name.'.'),
            };
        }

        if ($options->help || $options->version) {
            return $options;
        }
        if (count($positional) !== 1) {
            throw new InvalidArgumentException('Give exactly one app directory.');
        }
        $options->app = $positional[0];
        if ($options->lazyLoadingLog !== null && $options->runTests !== null) {
            throw new InvalidArgumentException('Use either --lazy-loading-log or --run-tests, not both.');
        }

        return $options;
    }

    public function skips(string $stage): bool
    {
        return in_array($stage, $this->skip, true);
    }

    /**
     * @param list<string> $allowed
     */
    private static function oneOf(string $value, array $allowed, string $option): string
    {
        if (! in_array($value, $allowed, true)) {
            throw new InvalidArgumentException($option.' must be one of: '.implode(', ', $allowed).'.');
        }

        return $value;
    }

    private static function level(string $value): string
    {
        if ($value !== 'max' && preg_match('/^(10|[0-9])$/', $value) !== 1) {
            throw new InvalidArgumentException('--level must be 0-10 or max.');
        }

        return $value;
    }

    /**
     * @return list<string>
     */
    private static function stages(string $value): array
    {
        $stages = array_values(array_filter(array_map('trim', explode(',', $value)), static fn (string $s): bool => $s !== ''));
        foreach ($stages as $stage) {
            self::oneOf($stage, self::STAGES, '--skip');
        }

        return $stages;
    }
}
