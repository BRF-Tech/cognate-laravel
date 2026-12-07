<?php

declare(strict_types=1);

namespace Cognate\Diff;

use DOMDocument;
use DOMElement;
use InvalidArgumentException;
use Cognate\Audit\Facts\CopySetup;
use Cognate\Audit\Facts\EnvFile;
use Cognate\Audit\Facts\Shell;
use Cognate\Audit\Facts\Workspace;
use Cognate\Audit\LazyLoadingRecorder;
use Cognate\Cognate;
use RuntimeException;
use Throwable;

/**
 * `cognate-diff record <app-dir>`: copies the app into a work directory (the app itself is only
 * read), installs brf-tech/cognate-laravel into the copy, runs the copy's test suite with request
 * recording on, and writes a recording `cargo cognate diff` replays.
 *
 * `cognate-diff copy <work-dir> <name>`: a second code copy of the recorded app inside the same
 * work directory (`copies/<name>/app`), for a candidate you change on purpose.
 */
final class DiffCommand
{
    public const WORKDIR_MARKER = ReplayGuard::WORKDIR_MARKER;

    public const DATABASE = 'database/cognate-diff.sqlite';

    public const EXTENSION = PhpUnit\RecordingExtension::class;

    public const USAGE = <<<'TXT'
Usage:
  cognate-diff record <app-dir> [options]
  cognate-diff smoke <work-dir> [options]
  cognate-diff copy <work-dir> <name>

record   Copies the app to a work directory, adds brf-tech/cognate-laravel to the copy, runs the
         copy's test suite with request recording on (COGNATE_DIFF_RECORD) and writes a
         recording for `cargo cognate diff`. The app directory itself is only read.
smoke    Adds smoke requests to a recording: one request to every route that no recorded
         request reached (GET when the route takes it, otherwise its first other method),
         as a guest and as each guard's first user (the smallest key), after the app's own
         `migrate:fresh --seed` in the work copy. Parameters take the seeded copy's keys;
         a request the validator rejects is sent again with input built from the rules it
         applied; every request's writes are rolled back. Each is recorded like a test's
         request, marked `source: smoke`; `cargo cognate diff` replays them, and coverage
         counts them apart from the tests' requests.
copy     Makes another code copy of a recorded app in <work-dir>/copies/<name>/app, with
         the same .env (APP_KEY) and its own replay marker. Change it to try a candidate.

Options (record):
  --work-dir <dir>         Work directory (default: a directory under the system temp dir)
  --out <dir>              Where the recording goes (default: <work-dir>/recording). Must
                           not exist yet, or be empty.
  --run-tests=<command>    Test command, run by /bin/sh in the copy (default: vendor/bin/pest,
                           vendor/bin/phpunit or `php artisan test`, whichever exists)
  --test-env <KEY=VALUE>   Environment for the test run (repeatable), e.g. a database
  --vendor <mode>          auto (default), install or copy; see cognate-facts --help
  --vendor-from <dir>      Copy this vendor/ directory into the copy instead
  --exclude <pattern>      Extra fnmatch() pattern not to copy (repeatable)
  --php <binary>           PHP binary for every child process (default: the one running this)
  --composer <path>        Composer binary (default: composer or composer.phar on PATH)
  --timeout <seconds>      Timeout of the test run (default: 3600)
  --smoke                  After the tests, add smoke requests (see `smoke`)
  --quiet                  No progress messages

Options (smoke):
  --out <dir>              The recording to add to (default: <work-dir>/recording)
  --test-env <KEY=VALUE>   Environment, as for record (repeatable), e.g. the database
  --no-seed                Don't run `migrate:fresh --seed` first: the database as it is
  --prepare <command>      An artisan command (with its arguments, split on spaces) to run
                           after the seeders and before the requests, e.g. the app's own
                           demo setup (repeatable; runs in the order given)
  --php <binary>           PHP binary (default: the one running this)
  --version | --help

The recording holds the requests exactly as the tests sent them, passwords and tokens
included (a replay needs them). Keep it on this machine; don't commit or upload it.

Exit codes: 0 the recording was written (failing tests are counted in it), 1 bad arguments
or the copy could not be set up.
TXT;

    /** @var array<string, mixed> */
    private array $options = [];

    private CopySetup $copy;

    /** @var list<array{severity: string, message: string}> */
    private array $errors = [];

    /**
     * @param list<string> $argv without the script name
     */
    public static function main(array $argv): int
    {
        $command = new self();
        try {
            $options = self::parse($argv);
        } catch (InvalidArgumentException $e) {
            fwrite(STDERR, 'cognate-diff: '.$e->getMessage()."\n\n".self::USAGE."\n");

            return 1;
        }
        if ($options['help']) {
            fwrite(STDOUT, self::USAGE."\n");

            return 0;
        }
        if ($options['version']) {
            fwrite(STDOUT, 'cognate-diff '.Cognate::VERSION."\n");

            return 0;
        }

        try {
            return match ($options['command']) {
                'copy' => $command->copy($options),
                'smoke' => $command->smoke($options),
                default => $command->record($options),
            };
        } catch (Throwable $e) {
            fwrite(STDERR, 'cognate-diff: '.$e->getMessage()."\n");

            return 1;
        }
    }

    /**
     * @param list<string> $argv
     * @return array<string, mixed>
     */
    public static function parse(array $argv): array
    {
        $options = [
            'command' => null, 'positional' => [], 'work_dir' => null, 'out' => null, 'run_tests' => null,
            'test_env' => [], 'vendor' => 'auto', 'vendor_from' => null, 'excludes' => [], 'php' => PHP_BINARY,
            'composer' => null, 'timeout' => 3600, 'quiet' => false, 'help' => false, 'version' => false,
            'smoke' => false, 'seed' => true, 'prepare' => [],
        ];
        $withValue = ['--work-dir', '--out', '--test-env', '--vendor', '--vendor-from', '--exclude', '--php', '--composer', '--timeout', '--prepare'];
        for ($i = 0; $i < count($argv); $i++) {
            $arg = $argv[$i];
            if (! str_starts_with($arg, '--')) {
                $options['positional'][] = $arg;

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
                '--work-dir' => $options['work_dir'] = (string) $value,
                '--out' => $options['out'] = (string) $value,
                '--run-tests' => $options['run_tests'] = (string) $value,
                '--test-env' => $options['test_env'] = [...$options['test_env'], ...self::envPair((string) $value)],
                '--vendor' => $options['vendor'] = in_array($value, ['auto', 'install', 'copy'], true) ? $value : throw new InvalidArgumentException('--vendor must be auto, install or copy.'),
                '--vendor-from' => $options['vendor_from'] = (string) $value,
                '--exclude' => $options['excludes'][] = (string) $value,
                '--php' => $options['php'] = (string) $value,
                '--composer' => $options['composer'] = (string) $value,
                '--timeout' => $options['timeout'] = max(1, (int) $value),
                '--quiet' => $options['quiet'] = true,
                '--smoke' => $options['smoke'] = true,
                '--no-seed' => $options['seed'] = false,
                '--prepare' => $options['prepare'][] = trim((string) $value) !== '' ? trim((string) $value) : throw new InvalidArgumentException('--prepare needs an artisan command.'),
                '--help' => $options['help'] = true,
                '--version' => $options['version'] = true,
                default => throw new InvalidArgumentException('Unknown option '.$name.'.'),
            };
        }
        if ($options['help'] || $options['version']) {
            return $options;
        }
        $command = array_shift($options['positional']);
        if (! in_array($command, ['record', 'smoke', 'copy'], true)) {
            throw new InvalidArgumentException('Give a command: record, smoke or copy.');
        }
        $options['command'] = $command;
        $expected = $command === 'copy' ? 2 : 1;
        if (count($options['positional']) !== $expected) {
            throw new InvalidArgumentException(match ($command) {
                'record' => 'Give exactly one app directory.',
                'smoke' => 'Give exactly one work directory.',
                default => 'Give the work directory and a name for the copy.',
            });
        }
        if ($command === 'copy' && preg_match('/^[A-Za-z0-9_-]{1,40}$/', $options['positional'][1]) !== 1) {
            throw new InvalidArgumentException('The copy name may only use letters, digits, - and _.');
        }

        return $options;
    }

    /**
     * @return array<string, string>
     */
    private static function envPair(string $value): array
    {
        if (preg_match('/^([A-Za-z_][A-Za-z0-9_]*)=(.*)$/s', $value, $m) !== 1) {
            throw new InvalidArgumentException('--test-env needs KEY=VALUE.');
        }

        return [$m[1] => $m[2]];
    }

    /**
     * @param array<string, mixed> $options
     */
    public function record(array $options): int
    {
        $this->options = $options;
        $source = realpath($options['positional'][0]);
        if ($source === false || ! is_file($source.'/artisan')) {
            throw new RuntimeException($options['positional'][0].' is not a Laravel app (no artisan file).');
        }
        $source = rtrim(str_replace('\\', '/', $source), '/');
        $workDir = $options['work_dir'] ?? self::defaultWorkDir($source);
        $shell = new Shell(rtrim($workDir, '/').'/tmp');
        $this->copy = $this->copySetup($shell);

        $workspace = new Workspace($source, $workDir, $options['excludes'], self::WORKDIR_MARKER, self::DATABASE);
        $out = self::absolute($options['out'] ?? $workspace->workDir.'/recording');
        if (str_starts_with($out.'/', $source.'/')) {
            throw new RuntimeException('The recording directory must be outside the app: '.$out);
        }
        if (is_dir($out) && array_diff(scandir($out) ?: [], ['.', '..']) !== []) {
            throw new RuntimeException('The recording directory '.$out.' is not empty. Remove it yourself or pick another --out.');
        }

        $this->log('copying '.$source.' to '.$workspace->appDir);
        $this->copy->appDir = $workspace->appDir;
        $copyVendor = $options['vendor'] === 'copy' && $options['vendor_from'] === null;
        $prepared = $workspace->prepare($copyVendor);
        $this->copy->envKeys = $prepared['env_key_names'];
        $vendor = $this->copy->installVendor($workspace, $options['vendor'], $options['vendor_from'], $copyVendor);
        $installed = $this->copy->installedVersions();
        // Already installed is not enough: package discovery reads the provider list from
        // vendor/composer/installed.json, which `composer install` copies from the lock. An app
        // that locked an older brf-tech/cognate-laravel (for cognate-facts) has no Diff provider there,
        // and nothing would be recorded. Requiring the package again refreshes that entry.
        if (! isset($installed['brf-tech/cognate-laravel'])
            || ! is_file($workspace->appDir.'/vendor/brf-tech/cognate-laravel/php/src/Diff/DiffServiceProvider.php')
            || ! self::discoversProvider($workspace->appDir)) {
            $this->copy->requirePackage('brf-tech/cognate-laravel:'.Cognate::VERSION, Cognate::VERSION);
            if (! self::discoversProvider($workspace->appDir)) {
                throw new RuntimeException('brf-tech/cognate-laravel is installed in the copy, but its metadata in vendor/composer/installed.json does not list '.DiffServiceProvider::class.', so request recording would never start.');
            }
        }
        $this->copy->discoverPackages();
        $phpunit = $this->addExtension($workspace->appDir);
        $token = ReplayGuard::writeMarker($workspace->appDir, $workspace->workDir);
        unset($token);

        if (! is_dir($out) && ! @mkdir($out, 0777, true) && ! is_dir($out)) {
            throw new RuntimeException('Cannot create '.$out);
        }
        $command = $this->testCommand($workspace->appDir);
        // PHPUnit applies an <env force="true"> over the process environment, so such a
        // --test-env never reaches the tests (a forced DB_DATABASE keeps its own database, which
        // must then exist). Names only: a value may be a secret.
        $forced = array_values(array_intersect(array_keys($options['test_env']), self::phpunitForcedEnv($workspace->appDir)));
        if ($forced !== []) {
            $this->error('The copy\'s phpunit.xml forces '.implode(', ', $forced).' (force="true"), so --test-env '.implode(', ', $forced).' has no effect on the tests: they use phpunit.xml\'s value.', 'warning');
        }
        $this->log('running the test suite with request recording: '.implode(' ', $command));
        $started = microtime(true);
        $env = $this->copy->childEnv([...$options['test_env'], RecordRequests::ENV => $out]);
        $result = $shell->run($command, $workspace->appDir, $env, $options['timeout']);
        $seconds = round(microtime(true) - $started, 2);

        $smoke = null;
        if ($options['smoke']) {
            $smoke = $this->smokeRun($workspace->appDir, $out, $options['test_env'], $options['seed'], $prepared['env_key_names'], $options['prepare']);
        }

        $summary = self::summarize($out);
        if ($summary['requests'] === 0) {
            $this->error('No request was recorded. Test exit '.$result['exit'].': '.Shell::tail($result['stdout']."\n".$result['stderr'], 12), 'warning');
        }
        if ($result['exit'] !== 0) {
            $this->error('The test suite exited with '.$result['exit'].'; the requests of the tests that ran are recorded. '.Shell::tail($result['stdout']."\n".$result['stderr'], 6), 'info');
        }

        $manifest = [
            'schema' => RecordRequests::SCHEMA,
            'generated_at' => gmdate('Y-m-d\TH:i:s\Z'),
            'generator' => ['package' => 'brf-tech/cognate-laravel', 'version' => Cognate::VERSION, 'php' => $this->copy->phpVersion()],
            'app' => [
                'name' => basename($source),
                'copy' => $workspace->appDir,
                'work_dir' => $workspace->workDir,
                'laravel' => $installed['laravel/framework'] ?? null,
            ],
            'setup' => ['vendor' => $vendor, 'phpunit_config' => $phpunit, 'dropped_repositories' => $this->copy->droppedRepositories],
            'tests' => [
                'command' => implode(' ', $command),
                'env_keys' => array_keys($options['test_env']),
                'exit' => $result['exit'],
                'timed_out' => $result['timed_out'],
                'seconds' => $seconds,
            ],
            'summary' => $summary,
            'errors' => $this->errors,
        ];
        if ($smoke !== null) {
            $manifest['smoke'] = $smoke;
        }
        file_put_contents($out.'/manifest.json', json_encode($manifest, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR)."\n");

        $this->log(sprintf('recorded %d requests from %d tests (%s); recording: %s', $summary['requests'], $summary['tests_with_requests'], self::statusLine($summary['tests_by_status']), $out));
        foreach ($this->errors as $error) {
            $this->log('  ['.$error['severity'].'] '.strtok($error['message'], "\n"));
        }
        fwrite(STDOUT, $out."\n");

        return 0;
    }

    /**
     * `cognate-diff smoke <work-dir>`: smoke requests added to an existing recording.
     *
     * @param array<string, mixed> $options
     */
    public function smoke(array $options): int
    {
        $this->options = $options;
        $work = realpath($options['positional'][0]);
        if ($work === false || ! is_file($work.'/'.self::WORKDIR_MARKER) || ! is_file($work.'/app/artisan')) {
            throw new RuntimeException($options['positional'][0].' is not a cognate-diff work directory (no '.self::WORKDIR_MARKER.' or app/).');
        }
        $work = rtrim(str_replace('\\', '/', $work), '/');
        $out = self::absolute($options['out'] ?? $work.'/recording');
        if (! is_file($out.'/requests.jsonl')) {
            throw new RuntimeException($out.' holds no recording (requests.jsonl).');
        }
        $this->copy = $this->copySetup(new Shell($work.'/tmp'));
        $this->copy->appDir = $work.'/app';
        $envKeys = array_keys(EnvFile::parse((string) @file_get_contents($work.'/app/.env')));
        $smoke = $this->smokeRun($work.'/app', $out, $options['test_env'], $options['seed'], $envKeys, $options['prepare']);
        $manifestFile = $out.'/manifest.json';
        $manifest = is_file($manifestFile) ? json_decode((string) file_get_contents($manifestFile), true) : null;
        $manifest = is_array($manifest) ? $manifest : ['schema' => RecordRequests::SCHEMA];
        $manifest['smoke'] = $smoke;
        $manifest['summary'] = self::summarize($out);
        file_put_contents($manifestFile, json_encode($manifest, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR)."\n");
        fwrite(STDOUT, $out."\n");

        return 0;
    }

    /**
     * Seeds the work copy's database and sends the smoke requests (smoke.php), recorded into
     * $out. The environment is the tests' (phpunit.xml's <env> and <server>, then --test-env),
     * with every outgoing channel forced to a local driver whatever the tests set: mail
     * `array`, broadcasting `null`, queues `sync`, cache and session `array`. The copy's .env is
     * the throwaway one cognate-diff wrote (no real credential); smoke.php refuses outgoing
     * HTTP. A seeder that needs an outside service or a secret fails here, and the manifest
     * says so: the requests then run on the migrated, unseeded database.
     *
     * @param array<string, string> $testEnv
     * @param list<string> $envKeys keys of the copy's .env, which the children must not inherit
     * @param list<string> $prepare artisan commands to run after the seeders (`--prepare`)
     * @return array<string, mixed> the manifest's `smoke` section
     */
    private function smokeRun(string $appDir, string $out, array $testEnv, bool $seed, array $envKeys, array $prepare = []): array
    {
        $this->copy->envKeys = $envKeys;
        $isolation = [
            'MAIL_MAILER' => 'array',
            'BROADCAST_CONNECTION' => 'null',
            'BROADCAST_DRIVER' => 'null',
            'QUEUE_CONNECTION' => 'sync',
            'CACHE_STORE' => 'array',
            'CACHE_DRIVER' => 'array',
            'SESSION_DRIVER' => 'array',
        ];
        $base = [...self::phpunitEnv($appDir), ...$testEnv];
        // The seeders and the requests run in separate processes: an in-memory SQLite database
        // wouldn't outlive the first one. Use the copy's own database file instead (the replay
        // restores every request's snapshot, wherever it was taken).
        if (($base['DB_DATABASE'] ?? null) === ':memory:') {
            $base['DB_DATABASE'] = $appDir.'/'.self::DATABASE;
            if (! is_file($base['DB_DATABASE'])) {
                @touch($base['DB_DATABASE']);
            }
        }
        $env = $this->copy->childEnv([...$base, ...$isolation, RecordRequests::ENV => $out]);
        $pairs = [];
        foreach ($isolation as $key => $value) {
            $pairs[] = $key.'='.$value;
        }
        $this->log('smoke: isolated environment: '.implode(', ', $pairs).'; outgoing HTTP refused');
        $section = ['isolation' => $isolation, 'seed' => ['ran' => $seed, 'ok' => null, 'error' => null]];
        $shell = new Shell(dirname($out).'/tmp');
        if ($seed) {
            $this->log('smoke: migrate:fresh --seed in the work copy');
            $r = $shell->run($this->copy->artisan(['migrate:fresh', '--seed', '--force']), $appDir, $env, 1800);
            $section['seed']['ok'] = $r['exit'] === 0;
            if ($r['exit'] !== 0) {
                $section['seed']['error'] = Shell::tail($r['stdout']."\n".$r['stderr'], 8);
                $this->error('smoke: the seeders failed in the work copy; the smoke requests run on the migrated database without seed data. '.$section['seed']['error'], 'warning');
                $shell->run($this->copy->artisan(['migrate:fresh', '--force']), $appDir, $env, 1800);
            }
        }
        foreach ($prepare as $command) {
            $this->log('smoke: prepare: php artisan '.$command);
            $r = $shell->run($this->copy->artisan(preg_split('/\s+/', $command) ?: []), $appDir, $env, 1800);
            $row = ['command' => $command, 'exit' => $r['exit']];
            if ($r['exit'] !== 0) {
                $row['error'] = Shell::tail($r['stdout']."\n".$r['stderr'], 8);
                $this->error('smoke: prepare `'.$command.'` failed: '.$row['error'], 'warning');
            }
            $section['prepare'][] = $row;
        }
        // The routes a recorded request reached, by method and route URI (HEAD counts as GET).
        $skip = [];
        $handle = @fopen($out.'/requests.jsonl', 'rb');
        while ($handle !== false && ($line = fgets($handle)) !== false) {
            $record = json_decode($line, true);
            if (! is_array($record) || ($record['type'] ?? null) !== 'request') {
                continue;
            }
            $method = strtoupper((string) ($record['method'] ?? ''));
            $method = $method === 'HEAD' ? 'GET' : $method;
            $uri = $record['response']['route']['uri'] ?? null;
            if (is_string($uri) && $method !== '') {
                $path = trim($uri, '/');
                $skip[$method.' '.($path === '' ? '/' : $path)] = true;
            }
        }
        if ($handle !== false) {
            fclose($handle);
        }
        @mkdir(dirname($out).'/tmp', 0777, true);
        $plan = dirname($out).'/tmp/smoke-plan.json';
        file_put_contents($plan, json_encode(['skip' => array_keys($skip)], JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR));
        $r = $shell->run([...$this->copy->script(__DIR__.'/smoke.php'), $plan], $appDir, $env, 3600);
        $result = json_decode($r['stdout'], true);
        if (! is_array($result)) {
            $section['error'] = 'smoke.php exited with '.$r['exit'].': '.Shell::tail($r['stdout']."\n".$r['stderr'], 8);
            $this->error('smoke: '.$section['error'], 'warning');

            return $section;
        }
        $section['routes'] = count((array) ($result['routes'] ?? []));
        $section['identities'] = $result['identities'] ?? [];
        $section['requests'] = $result['requests'] ?? [];
        $section['errors'] = $result['errors'] ?? [];
        $this->log(sprintf('smoke: %d requests to %d routes as %s', count((array) $section['requests']), $section['routes'], implode(', ', (array) $section['identities'])));

        return $section;
    }

    /**
     * The `<env>` and `<server>` entries of the copy's phpunit.xml (or .dist), which the test
     * run gets from PHPUnit and the smoke requests get from here.
     *
     * @return array<string, string>
     */
    private static function phpunitEnv(string $appDir): array
    {
        foreach (['phpunit.xml', 'phpunit.xml.dist'] as $name) {
            if (! is_file($appDir.'/'.$name)) {
                continue;
            }
            $dom = new DOMDocument();
            if (! @$dom->load($appDir.'/'.$name)) {
                return [];
            }
            $env = [];
            foreach (['server', 'env'] as $tag) {
                foreach ($dom->getElementsByTagName($tag) as $node) {
                    if ($node instanceof DOMElement && $node->hasAttribute('name')) {
                        $env[$node->getAttribute('name')] = $node->getAttribute('value');
                    }
                }
            }

            return $env;
        }

        return [];
    }

    /**
     * The names of the copy's phpunit.xml (or .dist) `<env>` entries with `force="true"`, which
     * PHPUnit sets over the process environment.
     *
     * @return list<string>
     */
    public static function phpunitForcedEnv(string $appDir): array
    {
        foreach (['phpunit.xml', 'phpunit.xml.dist'] as $name) {
            if (! is_file($appDir.'/'.$name)) {
                continue;
            }
            $dom = new DOMDocument();
            if (! @$dom->load($appDir.'/'.$name)) {
                return [];
            }
            $forced = [];
            foreach ($dom->getElementsByTagName('env') as $node) {
                if ($node instanceof DOMElement && $node->hasAttribute('name') && strtolower($node->getAttribute('force')) === 'true') {
                    $forced[] = $node->getAttribute('name');
                }
            }

            return $forced;
        }

        return [];
    }

    /**
     * @param array<string, mixed> $options
     */
    public function copy(array $options): int
    {
        $this->options = $options;
        [$work, $name] = $options['positional'];
        $realWork = realpath($work);
        if ($realWork === false || ! is_file($realWork.'/'.self::WORKDIR_MARKER) || ! is_file($realWork.'/app/artisan')) {
            throw new RuntimeException($work.' is not a cognate-diff work directory (no '.self::WORKDIR_MARKER.' or app/).');
        }
        $realWork = rtrim(str_replace('\\', '/', $realWork), '/');
        $source = $realWork.'/app';
        $target = $realWork.'/copies/'.$name;

        $this->log('copying '.$source.' to '.$target.'/app (vendor included)');
        $workspace = new Workspace($source, $target, [], self::WORKDIR_MARKER, self::DATABASE);
        $prepared = $workspace->prepare(true);
        if (! copy($source.'/.env', $workspace->appDir.'/.env')) {
            throw new RuntimeException('Cannot copy the work copy\'s .env');
        }
        // Path-repository packages (brf-tech/cognate-laravel itself) are symlinks out of the tree,
        // which Workspace leaves out. Point them at the same target, absolutely.
        foreach ($prepared['skipped_symlinks'] as $relative) {
            $resolved = realpath($source.'/'.$relative);
            $link = $workspace->appDir.'/'.$relative;
            if ($resolved !== false && ! file_exists($link) && ! is_link($link) && is_dir(dirname($link))) {
                symlink($resolved, $link);
            }
        }
        ReplayGuard::writeMarker($workspace->appDir, $realWork);
        fwrite(STDOUT, $workspace->appDir."\n");

        return 0;
    }

    /**
     * Adds the recording extension to the copy's phpunit.xml (or phpunit.xml.dist).
     */
    private function addExtension(string $appDir): ?string
    {
        foreach (['phpunit.xml', 'phpunit.xml.dist'] as $name) {
            $file = $appDir.'/'.$name;
            if (! is_file($file)) {
                continue;
            }
            $dom = new DOMDocument();
            $dom->preserveWhiteSpace = true;
            if (! @$dom->load($file)) {
                $this->error($name.' could not be parsed; tests are named from the call stack instead.', 'warning');

                return $name;
            }
            $root = $dom->documentElement;
            if (! $root instanceof DOMElement) {
                return $name;
            }
            $extensions = null;
            foreach ($root->childNodes as $child) {
                if ($child instanceof DOMElement && $child->nodeName === 'extensions') {
                    $extensions = $child;
                }
            }
            if ($extensions === null) {
                $extensions = $dom->createElement('extensions');
                $root->appendChild($extensions);
            }
            foreach ($extensions->childNodes as $child) {
                if ($child instanceof DOMElement && $child->getAttribute('class') === self::EXTENSION) {
                    return $name;
                }
            }
            $bootstrap = $dom->createElement('bootstrap');
            $bootstrap->setAttribute('class', self::EXTENSION);
            $extensions->appendChild($bootstrap);
            $dom->save($file);

            return $name;
        }
        $this->error('No phpunit.xml in the app; tests are named from the call stack instead.', 'warning');

        return null;
    }

    /**
     * @return list<string>
     */
    private function testCommand(string $appDir): array
    {
        $custom = $this->options['run_tests'];
        if (is_string($custom) && $custom !== '') {
            return ['/bin/sh', '-c', $custom];
        }
        foreach (['vendor/bin/pest', 'vendor/bin/phpunit'] as $runner) {
            if (is_file($appDir.'/'.$runner)) {
                return [$this->options['php'], $runner];
            }
        }

        return $this->copy->artisan(['test']);
    }

    /**
     * Counts what a recording holds.
     *
     * @return array<string, mixed>
     */
    public static function summarize(string $out): array
    {
        $requests = 0;
        $errors = 0;
        $tests = [];
        $byStatus = [];
        $drivers = [];
        $handle = @fopen($out.'/requests.jsonl', 'rb');
        while ($handle !== false && ($line = fgets($handle)) !== false) {
            $record = json_decode($line, true);
            if (! is_array($record)) {
                continue;
            }
            if (($record['type'] ?? null) === 'test') {
                $status = (string) ($record['status'] ?? 'unknown');
                $byStatus[$status] = ($byStatus[$status] ?? 0) + 1;

                continue;
            }
            $requests++;
            if (isset($record['recorder_error']) || isset($record['snapshot_error'])) {
                $errors++;
            }
            $tests[(string) ($record['test'] ?? '')] = true;
            $driver = (string) ($record['db_driver'] ?? 'none');
            $drivers[$driver] = ($drivers[$driver] ?? 0) + 1;
        }
        if ($handle !== false) {
            fclose($handle);
        }
        ksort($byStatus);
        ksort($drivers);

        return [
            'requests' => $requests,
            'requests_with_recorder_errors' => $errors,
            'tests_with_requests' => count($tests),
            'tests_by_status' => $byStatus === [] ? new \stdClass() : $byStatus,
            'db_drivers' => $drivers === [] ? new \stdClass() : $drivers,
            'snapshots' => count(glob($out.'/snapshots/*.json') ?: []),
            'blobs' => count(glob($out.'/blobs/*') ?: []),
        ];
    }

    /**
     * @param array<string, int>|object $byStatus
     */
    private static function statusLine(array|object $byStatus): string
    {
        $parts = [];
        foreach ((array) $byStatus as $status => $count) {
            $parts[] = $count.' '.$status;
        }

        return $parts === [] ? 'no test events' : implode(', ', $parts);
    }

    private function copySetup(Shell $shell): CopySetup
    {
        return new CopySetup(
            $shell,
            $this->options['php'],
            $this->options['composer'],
            fn (string $message) => $this->log($message),
            fn (string $message, string $severity) => $this->error($message, $severity),
            [RecordRequests::ENV, ReplayGuard::ENV, LazyLoadingRecorder::ENV],
        );
    }

    public static function defaultWorkDir(string $source): string
    {
        $name = preg_replace('/[^A-Za-z0-9_.-]/', '-', basename($source)) ?: 'app';

        return rtrim(str_replace('\\', '/', sys_get_temp_dir()), '/').'/cognate-diff/'.$name.'-'.substr(sha1($source), 0, 10);
    }

    /**
     * Whether Laravel's package discovery in the app will register the recording provider:
     * the brf-tech/cognate-laravel entry of vendor/composer/installed.json lists it.
     */
    public static function discoversProvider(string $appDir): bool
    {
        $file = $appDir.'/vendor/composer/installed.json';
        if (! is_file($file)) {
            return false;
        }
        $installed = json_decode((string) file_get_contents($file), true);
        $packages = is_array($installed) ? ($installed['packages'] ?? $installed) : [];
        foreach (is_array($packages) ? $packages : [] as $package) {
            if (is_array($package) && ($package['name'] ?? null) === 'brf-tech/cognate-laravel') {
                $providers = $package['extra']['laravel']['providers'] ?? [];

                return is_array($providers) && in_array(DiffServiceProvider::class, $providers, true);
            }
        }

        return false;
    }

    private static function absolute(string $path): string
    {
        $path = str_replace('\\', '/', $path);
        if (! str_starts_with($path, '/') && preg_match('#^[A-Za-z]:/#', $path) !== 1) {
            $path = str_replace('\\', '/', (string) getcwd()).'/'.$path;
        }

        return rtrim($path, '/');
    }

    private function error(string $message, string $severity): void
    {
        $this->errors[] = ['severity' => $severity, 'message' => $message];
    }

    private function log(string $message): void
    {
        if (! ($this->options['quiet'] ?? false)) {
            fwrite(STDERR, '[cognate-diff] '.$message."\n");
        }
    }
}
