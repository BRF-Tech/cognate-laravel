<?php

declare(strict_types=1);

namespace Cognate\Audit\Facts;

use InvalidArgumentException;
use Cognate\Audit\LazyLoadingRecorder;
use Cognate\Cognate;
use RuntimeException;
use stdClass;
use Throwable;

/**
 * `cognate-facts <app-dir>`: runs every stage and writes one `cognate.php-facts/1` file.
 * A stage that fails is recorded in `errors` and the next stage still runs.
 */
final class FactsCommand
{
    public const SCHEMA = 'cognate.php-facts/1';

    /** @var array{string, string}|null */
    private ?array $appKeys = null;

    /** The work copy's database connection (EnvFile sets DB_CONNECTION to it). */
    private const WORK_CONNECTION = 'sqlite';

    /** The second SQLite database the tenant migrations go into, in the work directory (TenantSchema). */
    private const TENANT_DATABASE = 'cognate-facts-tenant.sqlite';

    private Options $options;

    private Shell $shell;

    /** Directory PHPStan, Composer and artisan run in (the copy, or the app with --in-place). */
    private string $appDir = '';

    private string $workDir = '';

    /** Vendor install, composer require, artisan and the children's environment (shared with cognate-diff). */
    private CopySetup $copy;

    /** @var list<array<string, mixed>> */
    private array $errors = [];

    /** @var array<string, array<string, mixed>> */
    private array $stages = [];

    /** @var array<string, mixed>|null */
    private ?array $phpstanFacts = null;

    /** @var list<mixed> */
    private array $routes = [];

    /** @var array<string, list<string>>|null */
    private ?array $forwardGuard = null;

    /** @var list<array<string, mixed>> */
    private array $models = [];

    /** @var list<string>|null the app's own service providers, in registration order */
    private ?array $providers = null;

    /** @var array{events: object, wildcards: list<string>}|null the listeners of the app's own events */
    private ?array $events = null;

    /** @var array{unguarded: bool, prevents_silent_discards: bool, snake_attributes: bool}|null what the booted app sets for every model */
    private ?array $massAssignment = null;

    /** @var list<string>|null */
    private ?array $bladeDirectives = null;

    /** the macros of the app and its packages, by class */
    private ?stdClass $macros = null;

    /** @var array{global: list<string>, groups: object, aliases: object}|null */
    private ?array $httpMiddleware = null;

    /** @var array{roots: list<string>, read: array<string, string>, other: array<string, string>}|null the hashes of the files the facts were taken from */
    private ?array $sources = null;

    /** @var array<string, mixed> */
    private array $lazyLoading = ['recorded' => false, 'violations' => []];

    /** @var array{source: string, classes: list<string>}|null the models model:show runs for */
    private ?array $modelClasses = null;

    /** @var array<string, mixed>|null the tenancy config and the models' connections (tenancy.php) */
    private ?array $tenancy = null;

    /** The tenant database, once at least one tenant migration ran into it. */
    private ?string $tenantDatabase = null;

    /**
     * @param list<string> $argv without the script name
     */
    public static function main(array $argv): int
    {
        try {
            $options = Options::parse($argv);
        } catch (InvalidArgumentException $e) {
            fwrite(STDERR, 'cognate-facts: '.$e->getMessage()."\n\n".Options::USAGE."\n");

            return 1;
        }
        if ($options->help) {
            fwrite(STDOUT, Options::USAGE."\n");

            return 0;
        }
        if ($options->version) {
            fwrite(STDOUT, 'cognate-facts '.Cognate::VERSION."\n");

            return 0;
        }

        try {
            return (new self())->run($options);
        } catch (Throwable $e) {
            fwrite(STDERR, 'cognate-facts: '.$e->getMessage()."\n");

            return 1;
        }
    }

    public function run(Options $options): int
    {
        $this->options = $options;
        $source = realpath($options->app);
        if ($source === false || ! is_file($source.'/artisan')) {
            throw new RuntimeException($options->app.' is not a Laravel app (no artisan file).');
        }
        $source = rtrim(str_replace('\\', '/', $source), '/');

        $this->workDir = $options->workDir !== null ? $options->workDir : Workspace::defaultWorkDir($source);
        $this->shell = new Shell(rtrim($this->workDir, '/').'/tmp');
        $this->copy = new CopySetup(
            $this->shell,
            $options->php,
            $options->composer,
            fn (string $message) => $this->log($message),
            fn (string $message, string $severity) => $this->error('setup', $message, $severity),
            [LazyLoadingRecorder::ENV],
        );

        if ($options->inPlace) {
            $this->appDir = $source;
            $this->copy->appDir = $source;
            $this->ensureWorkDir();
            $this->stages['setup'] = ['status' => 'ok', 'mode' => 'in-place'];
        } else {
            $this->setup($source);
        }

        // "partial": the app is installed but an audit package is missing; the stages that
        // need it fail on their own and the artisan stages still run.
        $ready = in_array($this->stages['setup']['status'] ?? 'failed', ['ok', 'partial'], true);
        $this->stage('phpstan', $ready, fn () => $this->phpstan());
        $this->stage('migrate', $ready && ($options->migrate ?? ! $options->inPlace) && ! $options->skips('model:show'), fn () => $this->migrate());
        $this->stage('route:list', $ready, fn () => $this->routeList());
        $this->stage('model:show', $ready, fn () => $this->modelShow());
        $this->stage('sources', $ready && $this->routes !== [], fn () => $this->sourceHashes($source));
        $this->stage('lazy_loading', $options->lazyLoadingLog !== null || ($ready && $options->runTests !== null), fn () => $this->lazyLoading());

        // Fail closed: facts without the app's models must not pass for an app without casts.
        $incomplete = self::unusable($this->stages);
        if ($incomplete !== null) {
            $this->error('facts', ucfirst($incomplete).'. The facts are incomplete: the file is written so its errors can be read, marked "status": "incomplete", and the generators refuse it.');
        }

        $document = $this->document($source, $incomplete);
        $this->write($document);

        $failed = array_filter($this->errors, static fn (array $e): bool => $e['severity'] === 'error');
        $this->log(sprintf('wrote %s (%d errors, %d warnings)%s', $options->out, count($failed), count($this->errors) - count($failed), $incomplete !== null ? ', incomplete' : ''));
        foreach ($this->errors as $error) {
            $this->log(sprintf('  [%s] %s: %s', $error['severity'], $error['stage'], strtok($error['message'], "\n")));
        }

        if ($incomplete !== null) {
            return 4;
        }

        return $options->strict && $failed !== [] ? 3 : 0;
    }

    /**
     * Why the facts can't be used (cognate-facts then exits 4 and marks the file incomplete), or
     * null: setup failed, so no stage ran; the app has models and model:show showed none of them;
     * or every artisan stage that ran (migrate, route:list, model:show) failed. An app without
     * models, and a run that skipped those stages, are complete.
     *
     * @param array<string, array<string, mixed>> $stages
     */
    public static function unusable(array $stages): ?string
    {
        if (($stages['setup']['status'] ?? null) === 'failed') {
            return 'setup failed, so no stage ran';
        }
        $show = $stages['model:show'] ?? [];
        if (($show['status'] ?? 'skipped') !== 'skipped' && ($show['models'] ?? 0) > 0 && ($show['ok'] ?? 0) === 0) {
            return sprintf("model:show showed none of the app's %d models", $show['models']);
        }
        $ran = [];
        foreach (['migrate', 'route:list', 'model:show'] as $name) {
            $status = $stages[$name]['status'] ?? 'skipped';
            if ($status !== 'skipped') {
                $ran[$name] = $status;
            }
        }
        if ($ran !== [] && array_values(array_unique($ran)) === ['failed']) {
            return 'every artisan stage that ran failed ('.implode(', ', array_keys($ran)).')';
        }

        return null;
    }

    private function setup(string $source): void
    {
        $started = microtime(true);
        $info = ['status' => 'ok', 'mode' => 'isolated', 'work_dir' => $this->workDir];

        try {
            $workspace = new Workspace($source, $this->workDir, $this->options->excludes);
            $this->workDir = $workspace->workDir;
            $this->appDir = $workspace->appDir;
            $this->copy->appDir = $workspace->appDir;
            $this->log('copying '.$source.' to '.$this->appDir);
            $copyVendor = $this->options->vendor === 'copy' && $this->options->vendorFrom === null;
            $prepared = $workspace->prepare($copyVendor);
            $this->copy->envKeys = $prepared['env_key_names'];
            unset($prepared['env_key_names']);
            $info += $prepared;
            $info['vendor'] = $this->copy->installVendor($workspace, $this->options->vendor, $this->options->vendorFrom, $copyVendor);
        } catch (Throwable $e) {
            $info['status'] = 'failed';
            $this->error('setup', $e->getMessage());
            $info['seconds'] = round(microtime(true) - $started, 2);
            $this->stages['setup'] = $info;

            return;
        }

        // brf-tech/cognate-laravel first: it has no dependencies, and the lazy-loading recorder
        // needs it even when Larastan can't be installed (e.g. Laravel 10).
        $info['composer_require'] = [];
        $info['with_all_dependencies'] = [];
        foreach ($this->auditPackages() as $package) {
            try {
                $withAll = $this->copy->requirePackage($package, Cognate::VERSION);
                $info['composer_require'][] = $package;
                if ($withAll) {
                    $info['with_all_dependencies'][] = $package;
                }
            } catch (Throwable $e) {
                $info['status'] = 'partial';
                $this->error('setup', $e->getMessage());
            }
        }
        $info['dropped_repositories'] = $this->copy->droppedRepositories;
        $this->copy->discoverPackages();

        $info['seconds'] = round(microtime(true) - $started, 2);
        $this->stages['setup'] = $info;
    }

    /**
     * The packages the copy still needs, brf-tech/cognate-laravel first.
     *
     * @return list<string>
     */
    private function auditPackages(): array
    {
        // Composer's record, not the files: a re-run copies vendor/ over the last one, and a
        // package directory left from then is not installed as far as the autoloader knows.
        $installed = $this->installedVersions();
        $packages = [];
        if (! isset($installed['brf-tech/cognate-laravel']) || ! is_file($this->appDir.'/vendor/brf-tech/cognate-laravel/php/src/Audit/PhpStan/extension.neon')) {
            $packages[] = 'brf-tech/cognate-laravel:'.Cognate::VERSION;
        }
        if (! isset($installed['larastan/larastan']) || ! is_file($this->appDir.'/vendor/larastan/larastan/extension.neon')) {
            $packages[] = 'larastan/larastan:'.$this->options->larastan;
        }

        return $packages;
    }

    private function phpstan(): array
    {
        $phpstan = is_file($this->appDir.'/vendor/bin/phpstan') ? 'vendor/bin/phpstan' : 'vendor/phpstan/phpstan/phpstan';
        if (! is_file($this->appDir.'/'.$phpstan)) {
            throw new RuntimeException('PHPStan is not installed in '.$this->appDir.' (require larastan/larastan ^3).');
        }
        $extension = $this->appDir.'/vendor/brf-tech/cognate-laravel/php/src/Audit/PhpStan/extension.neon';
        if (! is_file($extension)) {
            throw new RuntimeException('brf-tech/cognate-laravel is not installed in '.$this->appDir.'.');
        }

        $paths = $this->analysisPaths();
        if ($paths === []) {
            throw new RuntimeException('No app source directories found in vendor/composer/autoload_psr4.php.');
        }

        $output = $this->workDir.'/phpstan-facts.json';
        $config = $this->workDir.'/phpstan.neon';
        file_put_contents($config, $this->phpstanConfig($paths, $extension, $output));

        $command = [$this->options->php, '-d', 'memory_limit='.$this->options->memoryLimit, $phpstan, 'analyse', '-c', $config, '--error-format=cognateFacts', '--no-progress', '--no-interaction', '--memory-limit='.$this->options->memoryLimit];
        if ($this->options->level !== null) {
            $command[] = '--level='.$this->options->level;
        }

        $this->log('phpstan analyse ('.count($paths).' paths, level '.($this->options->level ?? 'none').')');
        $started = time();
        $result = $this->shell->run($command, $this->appDir, $this->childEnv(), $this->options->timeout);
        clearstatcache(true, $output);
        if (! is_file($output) || filemtime($output) < $started) {
            throw new RuntimeException('PHPStan did not write the facts (exit '.$result['exit'].($result['timed_out'] ? ', timed out' : '').'): '.Shell::tail($result['stderr']."\n".$result['stdout'], 15));
        }

        $facts = json_decode((string) file_get_contents($output), true);
        if (! is_array($facts) || ! isset($facts['types'])) {
            throw new RuntimeException('PHPStan wrote an unreadable facts file: '.$output);
        }
        $this->phpstanFacts = $facts;

        $analysis = $facts['analysis'] ?? [];
        foreach ($analysis['internal_errors'] ?? [] as $internal) {
            $this->error('phpstan', 'PHPStan internal error: '.$internal);
        }
        $general = $analysis['general_errors'] ?? [];
        $symbols = count($facts['types']['symbols'] ?? []);
        if (($analysis['facts_from'] ?? 'rule') !== 'rule' && ($analysis['internal_errors'] ?? []) === []) {
            // PHPStan stopped short (it calls these "severe errors") without an internal error.
            $this->error('phpstan', sprintf(
                'PHPStan did not finish the analysis; the facts hold the %d symbols collected before it stopped.%s',
                $symbols,
                $general !== [] ? ' PHPStan: '.implode(' | ', array_slice($general, 0, 5)) : '',
            ));
        } elseif ($symbols === 0) {
            $this->error('phpstan', 'PHPStan found no functions, methods or properties in '.implode(', ', array_map(fn (string $p): string => $this->relative($p), $paths)).($general !== [] ? '. PHPStan: '.implode(' | ', array_slice($general, 0, 5)) : '.'));
        } elseif ($general !== []) {
            $this->error('phpstan', 'PHPStan: '.implode(' | ', array_slice($general, 0, 5)), 'warning');
        }
        if (($analysis['app_errors'] ?? 0) > 0) {
            $this->error('phpstan', sprintf('PHPStan reported %d errors in the app%s. They are not part of the facts.', $analysis['app_errors'], $this->options->level !== null ? ' at level '.$this->options->level : ''), 'info');
        }
        if ($result['exit'] !== 0) {
            $this->error('phpstan', 'PHPStan exited with '.$result['exit'].' after writing the facts: '.Shell::tail($result['stderr'], 5), 'warning');
        }

        return [
            'status' => match (true) {
                $symbols === 0 => 'failed',
                ($analysis['facts_from'] ?? 'rule') === 'rule' && ($analysis['internal_errors'] ?? []) === [] => 'ok',
                default => 'partial',
            },
            'level' => $this->options->level,
            'paths' => array_map(fn (string $p): string => $this->relative($p), $paths),
            'migration_paths' => array_map(fn (string $p): string => $this->relative($p), $this->migrationDirectories()),
            'facts_from' => $analysis['facts_from'] ?? null,
            'app_errors' => $analysis['app_errors'] ?? null,
            'app_errors_by_identifier' => ($analysis['app_errors_by_identifier'] ?? []) === [] ? new stdClass() : $analysis['app_errors_by_identifier'],
            'internal_errors' => count($analysis['internal_errors'] ?? []),
            'general_errors' => count($general),
            'symbols' => $symbols,
            'exit' => $result['exit'],
        ];
    }

    /**
     * App source directories from Composer's PSR-4 map: inside the app, outside vendor/,
     * tests excluded. Plus autoloaded files outside those directories.
     *
     * @return list<string>
     */
    private function analysisPaths(): array
    {
        $root = $this->appDir;
        $psr4File = $root.'/vendor/composer/autoload_psr4.php';
        $filesFile = $root.'/vendor/composer/autoload_files.php';
        $map = is_file($psr4File) ? (static fn (string $f): mixed => require $f)($psr4File) : [];
        $files = is_file($filesFile) ? (static fn (string $f): mixed => require $f)($filesFile) : [];

        $dirs = [];
        foreach (is_array($map) ? $map : [] as $namespace => $namespaceDirs) {
            if (preg_match('/(^|\\\\)Tests?\\\\$/', (string) $namespace) === 1) {
                continue;
            }
            foreach ((array) $namespaceDirs as $dir) {
                $relative = $this->insideApp((string) $dir);
                if ($relative === null || ! is_dir($root.'/'.$relative) || preg_match('#(^|/)tests?(/|$)#i', $relative) === 1) {
                    continue;
                }
                $dirs[$relative] = true;
            }
        }
        $dirs = array_keys($dirs);
        sort($dirs, SORT_STRING);

        $kept = [];
        foreach ($dirs as $dir) {
            foreach ($kept as $parent) {
                if ($dir === $parent || str_starts_with($dir.'/', $parent.'/')) {
                    continue 2;
                }
            }
            $kept[] = $dir;
        }

        foreach (is_array($files) ? $files : [] as $file) {
            $relative = $this->insideApp((string) $file);
            if ($relative === null || ! is_file($root.'/'.$relative)) {
                continue;
            }
            foreach ($kept as $parent) {
                if (str_starts_with($relative, $parent.'/')) {
                    continue 2;
                }
            }
            $kept[] = $relative;
        }

        return array_map(static fn (string $p): string => $root.'/'.$p, $kept);
    }

    /**
     * @param list<string> $paths
     */
    private function phpstanConfig(array $paths, string $extension, string $output): string
    {
        $neon = static fn (string $value): string => str_replace('%', '%%', json_encode($value, JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR));
        $includes = [];
        $installer = $this->appDir.'/vendor/phpstan/extension-installer/src/GeneratedConfig.php';
        $installerLoadsLarastan = is_file($installer) && str_contains((string) file_get_contents($installer), 'larastan/larastan');
        if (! $installerLoadsLarastan) {
            $includes[] = $this->appDir.'/vendor/larastan/larastan/extension.neon';
        }
        $includes[] = $extension;

        $lines = ['# Generated by cognate-facts. Not the app\'s own PHPStan config.', 'includes:'];
        foreach ($includes as $include) {
            $lines[] = '    - '.$neon($include);
        }
        $lines[] = '';
        $lines[] = 'parameters:';
        $lines[] = '    paths:';
        foreach ($paths as $path) {
            $lines[] = '        - '.$neon($path);
        }
        $lines[] = '    excludePaths:';
        $lines[] = '        analyseAndScan:';
        $lines[] = '            - "*.blade.php"';
        $lines[] = '    tmpDir: '.$neon($this->workDir.'/phpstan-tmp');
        $lines[] = '    reportUnmatchedIgnoredErrors: false';
        if ($this->options->level === null) {
            // Only the cognate collectors and rule run; inference itself doesn't depend on the level.
            $lines[] = '    customRulesetUsed: true';
        }
        $migrations = $this->migrationDirectories();
        if ($migrations !== []) {
            // Larastan reads model columns from database/migrations only; modules keep theirs apart.
            $lines[] = '    databaseMigrationsPath:';
            foreach ($migrations as $directory) {
                $lines[] = '        - '.$neon($directory);
            }
        }
        $lines[] = '    cognateFacts:';
        $lines[] = '        root: '.$neon($this->appDir);
        $lines[] = '        output: '.$neon($output);

        return implode("\n", $lines)."\n";
    }

    /**
     * Migration directories for Larastan when the app has module migrations (nwidart
     * laravel-modules layout); empty means Larastan's default, database/migrations.
     *
     * @return list<string>
     */
    private function migrationDirectories(): array
    {
        $found = [
            ...(glob($this->appDir.'/Modules/*/database/migrations', GLOB_ONLYDIR) ?: []),
            ...(glob($this->appDir.'/Modules/*/Database/Migrations', GLOB_ONLYDIR) ?: []),
        ];
        // Migrations kept beside database/migrations (tenancy packages: database/tenant,
        // database/central): any other directory there whose files extend Migration.
        $others = [
            ...(glob($this->appDir.'/database/*', GLOB_ONLYDIR) ?: []),
            ...(glob($this->appDir.'/Modules/*/database/*', GLOB_ONLYDIR) ?: []),
        ];
        foreach ($others as $directory) {
            if (in_array(strtolower(basename($directory)), ['migrations', 'factories', 'seeders', 'seeds', 'schema'], true)) {
                continue;
            }
            foreach (array_slice(glob($directory.'/*.php') ?: [], 0, 20) as $file) {
                if (preg_match('/extends\s+\\\\?(Illuminate\\\\Database\\\\Migrations\\\\)?Migration\b/', (string) file_get_contents($file)) === 1) {
                    $found[] = $directory;

                    break;
                }
            }
        }
        if ($found === []) {
            return [];
        }
        $found = array_values(array_unique($found));
        sort($found);

        return [...(is_dir($this->appDir.'/database/migrations') ? [$this->appDir.'/database/migrations'] : []), ...$found];
    }

    private function migrate(): array
    {
        $this->log('php artisan migrate (work copy database)');
        $result = $this->shell->run($this->artisan(['migrate', '--force']), $this->appDir, $this->childEnv(), 900);
        $info = ['status' => 'ok'];
        if ($result['exit'] !== 0) {
            $this->error('migrate', 'php artisan migrate failed, model:show sees a partial schema: '.Shell::tail($result['stderr'] !== '' ? $result['stderr'] : $result['stdout'], 6), 'warning');
            $info = ['status' => 'failed', 'exit' => $result['exit']];
        }
        $tenant = $this->migrateTenant();
        if ($tenant !== null) {
            $info['tenant'] = $tenant;
        }

        return $info;
    }

    /**
     * The tenant migrations (TenantSchema) into a second SQLite database in the work directory,
     * one file at a time: a file that fails there (PostgreSQL-only SQL, say) is a warning, and the
     * files after it still run. model:show then shows every model against that database too. Null
     * when the app has no tenant migrations.
     *
     * @return array<string, mixed>|null
     */
    private function migrateTenant(): ?array
    {
        $this->tenancy = $this->tenancyFacts();
        $found = TenantSchema::directories($this->appDir, array_values(array_filter((array) ($this->tenancy['migration_paths'] ?? []), 'is_string')));
        if ($found['directories'] === []) {
            return null;
        }
        $files = TenantSchema::files($this->appDir, $found['directories']);
        $database = $this->workDir.'/'.self::TENANT_DATABASE;
        // Fresh, empty SQLite file on every run (our own file in our own work directory).
        file_put_contents($database, '');
        $this->log(sprintf('php artisan migrate, the %d tenant migrations one at a time (second database)', count($files)));

        $migrated = 0;
        foreach ($files as $file) {
            $path = str_starts_with($file, '/') ? $file : $this->appDir.'/'.$file;
            $result = $this->shell->run($this->artisan(['migrate', '--path='.$path, '--realpath', '--force']), $this->appDir, $this->tenantEnv($database), 900);
            if ($result['exit'] === 0) {
                $migrated++;

                continue;
            }
            $this->error(
                'migrate',
                sprintf("The tenant migration %s failed on the work copy's SQLite database (exit %d). The tenant migrations after it still ran; model:show lacks what this one would have created.", $file, $result['exit']),
                'warning',
                $file,
                Shell::tail($result['stderr'] !== '' ? $result['stderr'] : $result['stdout'], 12),
            );
        }
        if ($migrated > 0) {
            $this->tenantDatabase = $database;
        }
        $failed = count($files) - $migrated;

        return [
            'status' => $failed === 0 ? 'ok' : ($migrated > 0 ? 'partial' : 'failed'),
            'from' => $found['from'],
            'paths' => $found['directories'],
            'migrations' => count($files),
            'migrated' => $migrated,
            'failed' => $failed,
        ];
    }

    /**
     * The tenancy config and every model's connection name (tenancy.php), as arrays. A failure is
     * a warning: tenant migrations are then looked for in the conventional directories only, and
     * the columns decide each model's schema.
     *
     * @return array<string, mixed>|null
     */
    private function tenancyFacts(): ?array
    {
        $list = $this->workDir.'/tenancy-models.json';
        file_put_contents($list, json_encode($this->modelClasses()['classes'], JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR));
        $result = $this->shell->run([...$this->copy->script(__DIR__.'/tenancy.php'), $list], $this->appDir, $this->childEnv(), 600);
        $facts = self::decodeJson($result['stdout'], '{');
        if (! $facts instanceof stdClass || ! isset($facts->connections)) {
            $this->error('migrate', "reading the tenancy config and the models' connections failed (exit ".$result['exit']."): tenant migrations are looked for in the conventional directories only, and the columns decide each model's schema. ".Shell::tail($result['stderr'] !== '' ? $result['stderr'] : $result['stdout'], 6), 'warning');

            return null;
        }
        $tenancy = json_decode(json_encode($facts, JSON_THROW_ON_ERROR), true);

        return is_array($tenancy) ? $tenancy : null;
    }

    /**
     * The children's environment for the tenant database: the default connection on that file.
     *
     * @return array<string, string>
     */
    private function tenantEnv(string $database): array
    {
        return $this->childEnv(['DB_CONNECTION' => self::WORK_CONNECTION, 'DB_DATABASE' => $database, 'DB_URL' => '']);
    }

    private function routeList(): array
    {
        $this->log('php artisan route:list --json');
        $result = $this->shell->run($this->artisan(['route:list', '--json']), $this->appDir, $this->childEnv(['APP_KEY' => $this->appKeys()[0]]), 600);
        $routes = self::decodeJson($result['stdout'], '[');
        if (is_array($routes)) {
            $this->routes = $routes;

            $info = ['status' => 'ok', 'routes' => count($routes), 'router' => $this->routerFacts(), 'providers' => $this->providerFacts(), 'events' => $this->eventFacts(), 'mass_assignment' => $this->massAssignmentFacts(), 'blade_directives' => $this->bladeDirectiveFacts(), 'macros' => $this->macroFacts(), 'http_middleware' => $this->httpMiddlewareFacts()];
            if ($info['http_middleware'] === 'failed') {
                $info['status'] = 'partial';
            }

            return $info;
        }
        if (str_contains($result['stdout'], "doesn't have any routes")) {
            return ['status' => 'ok', 'routes' => 0];
        }

        throw new RuntimeException('php artisan route:list --json failed (exit '.$result['exit'].'): '.Shell::tail($result['stderr'] !== '' ? $result['stderr'] : $result['stdout'], 10));
    }

    /**
     * Adds what `route:list` doesn't print to each route: its `where()` constraints, the order
     * the router tries it in, its scheme restriction, its middleware with groups and aliases
     * resolved, and its route model bindings (route-wheres.php). Returns how many routes it
     * matched; a failure is a warning, since the routes themselves are complete without it.
     */
    private function routerFacts(): int|string
    {
        $result = $this->shell->run($this->copy->script(__DIR__.'/route-wheres.php'), $this->appDir, $this->childEnv(['APP_KEY' => $this->appKeys()[0]]), 600);
        $router = self::decodeJson($result['stdout'], '[');
        if (! is_array($router)) {
            $this->error('route:list', "reading the routes' where() constraints from the router failed (exit ".$result['exit'].'): '.Shell::tail($result['stderr'] !== '' ? $result['stderr'] : $result['stdout'], 6), 'warning');

            return 'failed';
        }
        // The router couldn't resolve middleware groups (RouteMiddleware): no route has
        // middleware_expanded, and the facts say why.
        foreach (explode("\n", $result['stderr']) as $line) {
            if (str_starts_with($line, RouteMiddleware::WARNING)) {
                $this->error('route:list', substr($line, strlen(RouteMiddleware::WARNING)), 'warning');
            }
        }

        $matched = self::mergeRouter($this->routes, $router);
        $this->writeKeyedUris($router);
        $this->forwardGuard = ForwardReads::policy($router) ?? ['headers' => []];

        return $matched;
    }

    /**
     * Two throwaway keys: the routes are read with both, so a path computed from the key shows.
     *
     * @return array{string, string}
     */
    private function appKeys(): array
    {
        return $this->appKeys ??= ['base64:'.base64_encode(random_bytes(32)), 'base64:'.base64_encode(random_bytes(32))];
    }

    /**
     * Writes the paths that are others with another app key as KeyedUris does, in route:list's
     * entries and the router's.
     *
     * @param  list<object>  $router
     */
    private function writeKeyedUris(array $router): void
    {
        $result = $this->shell->run($this->copy->script(__DIR__.'/route-wheres.php'), $this->appDir, $this->childEnv(['APP_KEY' => $this->appKeys()[1]]), 600);
        $again = self::decodeJson($result['stdout'], '[');
        [$written, $warnings] = KeyedUris::written($router, is_array($again) ? $again : [], ...$this->appKeys());
        foreach ($warnings as $warning) {
            $this->error('route:list', $warning, 'warning');
        }
        if ($written === []) {
            return;
        }
        foreach ([...$router, ...$this->routes] as $route) {
            foreach (['uri', 'listed_uri', 'permission_uri'] as $field) {
                if (isset($route->{$field})) {
                    $route->{$field} = $written[$route->{$field}] ?? $route->{$field};
                }
            }
        }
        // route:list sorts by URI, and the key decided the place of these.
        usort($this->routes, static fn (object $a, object $b): int => [$a->uri, $a->order ?? 0] <=> [$b->uri, $b->order ?? 0]);
    }

    /**
     * Gives each route:list entry what route-wheres.php read from the router for the same route
     * (domain, methods and URI), in place, and returns how many entries it matched. A newer
     * route:list (Laravel 13) prints a `{x:col}` binding field inside its required parameter, an
     * older one (Laravel 12) leaves it out (route-wheres.php `listed_uri`): an entry matches either
     * form, and router entries without `listed_uri` match by `uri`.
     *
     * @param  list<object>  $routes  route:list's entries
     * @param  list<object>  $router  route-wheres.php's routes, in router order
     */
    public static function mergeRouter(array $routes, array $router): int
    {
        $listed = [];
        $bare = [];
        foreach ($router as $route) {
            $prefix = ($route->domain ?? '').' '.implode('|', (array) $route->methods).' ';
            $listed[$prefix.($route->listed_uri ?? $route->uri)] ??= $route;
            $bare[$prefix.$route->uri] ??= $route;
        }
        $matched = 0;
        foreach ($routes as $route) {
            $key = ($route->domain ?? '').' '.$route->method.' '.$route->uri;
            $found = $listed[$key] ?? $bare[$key] ?? null;
            if ($found !== null) {
                // The connector takes its ID from route:list, including any binding fields.
                $found->permission_uri = $route->uri;
                $route->wheres = $found->wheres;
                $route->order = $found->order;
                $route->excluded_middleware = $found->excluded_middleware ?? [];
                $route->scheme = $found->scheme ?? null;
                if ($found->session_lock ?? false) {
                    $route->session_lock = true;
                }
                if (isset($found->defaults)) {
                    $route->defaults = $found->defaults;
                }
                if (isset($found->middleware_expanded)) {
                    $route->middleware_expanded = $found->middleware_expanded;
                }
                // Route model binding (route-wheres.php): absent from facts written before these
                // fields, and `bindings` absent where the handler's signature couldn't be read.
                if (isset($found->explicit_bindings)) {
                    $route->explicit_bindings = $found->explicit_bindings;
                }
                if (isset($found->bindings)) {
                    $route->bindings = $found->bindings;
                }
                $matched++;
            }
        }

        return $matched;
    }

    /**
     * The app's own service providers the application loaded, in registration order
     * (providers.php). A failure is a warning: the routes are complete without them.
     */
    private function providerFacts(): int|string
    {
        $result = $this->shell->run($this->copy->script(__DIR__.'/providers.php'), $this->appDir, $this->childEnv(), 600);
        $providers = self::decodeJson($result['stdout'], '[');
        if (! is_array($providers)) {
            $this->error('route:list', "reading the app's service providers failed (exit ".$result['exit'].'): '.Shell::tail($result['stderr'] !== '' ? $result['stderr'] : $result['stdout'], 6), 'warning');

            return 'failed';
        }
        $this->providers = [];
        foreach ($providers as $class) {
            if (is_string($class)) {
                $this->providers[] = $class;
            }
        }

        return count($this->providers);
    }

    /**
     * The listeners the booted app's event dispatcher holds for each of the app's own events, in
     * the order it calls them (events.php). A failure is a warning: the generator then leaves
     * every dispatch of an app event as a gap.
     */
    private function eventFacts(): int|string
    {
        $result = $this->shell->run($this->copy->script(__DIR__.'/events.php'), $this->appDir, $this->childEnv(), 600);
        $events = self::decodeJson($result['stdout'], '{');
        if (! $events instanceof stdClass || ! isset($events->events) || ! is_array($events->wildcards ?? null)) {
            $this->error('route:list', "reading the app's event listeners failed (exit ".$result['exit'].'): '.Shell::tail($result['stderr'] !== '' ? $result['stderr'] : $result['stdout'], 6), 'warning');

            return 'failed';
        }
        $this->events = ['events' => $events->events, 'wildcards' => array_values(array_filter($events->wildcards, 'is_string'))];

        return count((array) $events->events);
    }

    /**
     * The mass assignment switches the booted app holds for every model (mass-assignment.php). A
     * failure is a warning: the generator then leaves a write that drops a key as a gap.
     */
    private function massAssignmentFacts(): string
    {
        $result = $this->shell->run($this->copy->script(__DIR__.'/mass-assignment.php'), $this->appDir, $this->childEnv(), 600);
        $facts = self::decodeJson($result['stdout'], '{');
        if (! $facts instanceof stdClass || ! is_bool($facts->unguarded ?? null) || ! is_bool($facts->prevents_silent_discards ?? null) || ! is_bool($facts->snake_attributes ?? null)) {
            $this->error('route:list', "reading the app's mass assignment switches failed (exit ".$result['exit'].'): '.Shell::tail($result['stderr'] !== '' ? $result['stderr'] : $result['stdout'], 6), 'warning');

            return 'failed';
        }
        $this->massAssignment = ['unguarded' => $facts->unguarded, 'prevents_silent_discards' => $facts->prevents_silent_discards, 'snake_attributes' => $facts->snake_attributes];

        return 'read';
    }

    /**
     * The Blade directives the booted app and its packages registered (blade-directives.php). A
     * failure is a warning: the generator then reads the app's own code for them.
     */
    private function bladeDirectiveFacts(): int|string
    {
        $result = $this->shell->run($this->copy->script(__DIR__.'/blade-directives.php'), $this->appDir, $this->childEnv(), 600);
        $names = self::decodeJson($result['stdout'], '[');
        if (! is_array($names)) {
            $this->error('route:list', "reading the app's Blade directives failed (exit ".$result['exit'].'): '.Shell::tail($result['stderr'] !== '' ? $result['stderr'] : $result['stdout'], 6), 'warning');

            return 'failed';
        }
        $this->bladeDirectives = array_values(array_filter($names, 'is_string'));

        return count($this->bladeDirectives);
    }

    /**
     * The macros the booted app and its packages registered where Laravel runs one in place of a
     * method (macros.php). A failure is a warning: the generator then reads the app's own code for
     * them.
     */
    private function macroFacts(): int|string
    {
        $result = $this->shell->run($this->copy->script(__DIR__.'/macros.php'), $this->appDir, $this->childEnv(), 600);
        $macros = self::decodeJson($result['stdout'], '{');
        if (! $macros instanceof stdClass) {
            $this->error('route:list', "reading the app's macros failed (exit ".$result['exit'].'): '.Shell::tail($result['stderr'] !== '' ? $result['stderr'] : $result['stdout'], 6), 'warning');

            return 'failed';
        }
        $this->macros = $macros;

        return array_sum(array_map(static fn (mixed $names): int => count((array) $names), (array) $macros));
    }

    /**
     * The global middleware, the middleware groups and the aliases of the app booted as for a web
     * request (http-middleware.php). A failure is an error and leaves the field out: the generator
     * then answers 501 on every route it would generate, since any of them may run a middleware it
     * doesn't know of.
     */
    private function httpMiddlewareFacts(): string
    {
        $result = $this->shell->run($this->copy->script(__DIR__.'/http-middleware.php'), $this->appDir, $this->childEnv(), 600);
        $facts = self::httpMiddleware($result['exit'], $result['stdout']);
        if ($facts === null) {
            $this->error('route:list', "reading the app's HTTP middleware failed (exit ".$result['exit'].'), so the facts leave it out and the generators answer 501 on every route: '.Shell::tail($result['stderr'] !== '' ? $result['stderr'] : $result['stdout'], 6));

            return 'failed';
        }
        $this->httpMiddleware = $facts;

        return 'read';
    }

    /**
     * What http-middleware.php printed, or null when it didn't finish or printed something else.
     *
     * @return array{global: list<string>, groups: stdClass, aliases: stdClass, settings: stdClass}|null
     */
    public static function httpMiddleware(int $exit, string $stdout): ?array
    {
        $facts = $exit === 0 ? self::decodeJson($stdout, '{') : null;
        if (! $facts instanceof stdClass || ! is_array($facts->global ?? null) || ! ($facts->groups ?? null) instanceof stdClass || ! ($facts->aliases ?? null) instanceof stdClass || ! ($facts->settings ?? null) instanceof stdClass) {
            return null;
        }

        return ['global' => $facts->global, 'groups' => $facts->groups, 'aliases' => $facts->aliases, 'settings' => $facts->settings];
    }

    /**
     * The model classes model:show runs for: PHPStan's models, or the scan when PHPStan didn't
     * run; abstract ones left out.
     *
     * @return array{source: string, classes: list<string>}
     */
    private function modelClasses(): array
    {
        if ($this->modelClasses !== null) {
            return $this->modelClasses;
        }
        $source = 'phpstan';
        $candidates = $this->phpstanFacts['models'] ?? null;
        if (! is_array($candidates)) {
            $source = 'scan';
            $candidates = ModelScanner::scan($this->appDir);
        }
        $classes = [];
        foreach ($candidates as $model) {
            if (! ($model['abstract'] ?? false)) {
                $classes[] = (string) $model['class'];
            }
        }

        return $this->modelClasses = ['source' => $source, 'classes' => $classes];
    }

    /**
     * model:show for every model against the work copy's database, and again against the tenant
     * database when tenant migrations ran into it. Each model keeps one of the two results
     * (TenantSchema::pick): its known side's, else the one whose table has more columns, a tie
     * going to central. A table both found with different columns is a warning.
     */
    private function modelShow(): array
    {
        ['source' => $source, 'classes' => $classes] = $this->modelClasses();

        $this->log('php artisan model:show --json ('.count($classes).' models from '.$source.')');
        $central = $this->showModels($classes, $this->childEnv(), ! $this->options->inPlace);
        $tenant = null;
        if ($this->tenantDatabase !== null) {
            $this->log('php artisan model:show --json again, against the tenant database');
            $tenant = $this->showModels($classes, $this->tenantEnv($this->tenantDatabase), true);
        }

        $failed = 0;
        $overridden = 0;
        $tenantShown = 0;
        $kept = 0;
        $conflicts = 0;
        $placedBy = [];
        foreach ($classes as $index => $class) {
            $shown = $central[$index];
            $placement = [];
            $conflict = null;
            if ($tenant !== null) {
                $other = $tenant[$index];
                if ($other['raw'] !== null) {
                    $tenantShown++;
                }
                [$known, $knownBy] = TenantSchema::side($class, $this->tenancy);
                $pick = TenantSchema::pick($known, $knownBy, $shown['raw'], $other['raw']);
                if ($pick['schema'] === 'tenant') {
                    $shown = $other;
                    $kept++;
                }
                if ($pick['schema'] !== null) {
                    $placement = ['schema' => $pick['schema'], 'schema_by' => $pick['by']];
                    $placedBy[$pick['by']] = ($placedBy[$pick['by']] ?? 0) + 1;
                }
                if ($pick['conflict'] !== null) {
                    $conflicts++;
                    $conflict = self::conflictMessage($central[$index]['raw'], $pick);
                }
            }
            if ($shown['raw'] === null) {
                $failed++;
                $this->error('model:show', (string) $shown['message'], 'error', $class);

                continue;
            }
            $entry = ['class' => $class, 'raw' => $shown['raw']];
            if ($shown['override']) {
                $entry['database_override'] = self::WORK_CONNECTION;
                $overridden++;
                $this->error('model:show', $shown['message']."\nShown with --database=".self::WORK_CONNECTION.' instead (database_override): relations are complete, columns only if the table exists there.', 'warning', $class);
            }
            if ($conflict !== null) {
                $this->error('model:show', $conflict, 'warning', $class);
            }
            $this->models[] = $entry + $placement;
        }

        $info = [
            'status' => $failed === 0 ? 'ok' : ($failed < count($classes) ? 'partial' : 'failed'),
            'model_source' => $source,
            'models' => count($classes),
            'ok' => count($classes) - $failed,
            'database_override' => $overridden,
            'failed' => $failed,
        ];
        if ($tenant !== null) {
            ksort($placedBy, SORT_STRING);
            $info['tenant'] = ['shown' => $tenantShown, 'kept' => $kept, 'conflicts' => $conflicts, 'schema_by' => $placedBy === [] ? new stdClass() : $placedBy];
        }

        return $info;
    }

    /**
     * `model:show --json` for every class in parallel. A model on a connection of its own
     * (PostgreSQL, a tenant connection) can't reach its database from the work copy: with $retry,
     * a database error is retried on the SQLite connection of the same environment. The relations
     * come from the model class and are complete; columns only if that table was migrated there.
     *
     * @param list<string> $classes
     * @param array<string, string> $env
     * @return list<array{raw: stdClass|null, override: bool, message: string|null}>
     */
    private function showModels(array $classes, array $env, bool $retry): array
    {
        $jobs = [];
        foreach ($classes as $class) {
            $jobs[] = [$this->artisan(['model:show', $class, '--json']), $this->appDir, $env, 300];
        }
        $results = $this->shell->runMany($jobs, $this->options->jobs);

        $again = [];
        if ($retry) {
            foreach ($classes as $index => $class) {
                $result = $results[$index];
                if (! self::decodeJson($result['stdout'], '{') instanceof stdClass && preg_match('/SQLSTATE|QueryException|PDOException|could not find driver|Connection refused/i', $result['stdout'].$result['stderr']) === 1) {
                    $again[$index] = [$this->artisan(['model:show', $class, '--json', '--database='.self::WORK_CONNECTION]), $this->appDir, $env, 300];
                }
            }
        }
        $retried = $again !== [] ? array_combine(array_keys($again), $this->shell->runMany(array_values($again), $this->options->jobs)) : [];

        $shown = [];
        foreach ($classes as $index => $class) {
            $result = $results[$index];
            $raw = self::decodeJson($result['stdout'], '{');
            if ($raw instanceof stdClass) {
                $shown[] = ['raw' => $raw, 'override' => false, 'message' => null];

                continue;
            }
            $first = 'php artisan model:show failed (exit '.$result['exit'].'): '.Shell::tail($result['stderr'] !== '' ? $result['stderr'] : $result['stdout'], 4);
            if (isset($retried[$index])) {
                $raw = self::decodeJson($retried[$index]['stdout'], '{');
                if ($raw instanceof stdClass) {
                    $shown[] = ['raw' => $raw, 'override' => true, 'message' => $first];

                    continue;
                }
                $other = $retried[$index];
                $first .= "\nAlso failed with --database=".self::WORK_CONNECTION.': '.Shell::tail($other['stderr'] !== '' ? $other['stderr'] : $other['stdout'], 3);
            }
            $shown[] = ['raw' => null, 'override' => false, 'message' => $first];
        }

        return $shown;
    }

    /**
     * The warning for a table both databases have with different columns, and which side is kept.
     *
     * @param array{schema: string|null, by: string|null, conflict: array{central: list<string>, tenant: list<string>}|null} $pick
     */
    private static function conflictMessage(?stdClass $central, array $pick): string
    {
        $centralColumns = $pick['conflict']['central'] ?? [];
        $tenantColumns = $pick['conflict']['tenant'] ?? [];
        $onlyCentral = array_values(array_diff($centralColumns, $tenantColumns));
        $onlyTenant = array_values(array_diff($tenantColumns, $centralColumns));
        $why = match ($pick['by']) {
            'connection' => "the model's connection is the ".$pick['schema'].' connection',
            'tenancy_config' => 'the tenancy config names it as its tenant or domain model',
            default => match (true) {
                count($tenantColumns) > count($centralColumns) => 'side unknown, and the tenant table has more columns',
                count($tenantColumns) === count($centralColumns) => 'side unknown, and as many columns on both sides: a tie goes to central',
                default => 'side unknown, and the central table has more columns',
            },
        };

        return sprintf(
            'The table %s is in both the central and the tenant database with different columns (central %d, tenant %d; only central: %s; only tenant: %s). The %s columns are kept: %s.',
            is_string($central->table ?? null) ? $central->table : '?',
            count($centralColumns),
            count($tenantColumns),
            $onlyCentral === [] ? 'none' : implode(', ', $onlyCentral),
            $onlyTenant === [] ? 'none' : implode(', ', $onlyTenant),
            $pick['schema'],
            $why,
        );
    }

    private function lazyLoading(): array
    {
        if ($this->options->lazyLoadingLog !== null) {
            $log = $this->options->lazyLoadingLog;
            if (! is_file($log)) {
                throw new RuntimeException('Lazy-loading log not found: '.$log);
            }
            $summary = LazyLoadingRecorder::summarize($log);
            $this->lazyLoading = ['recorded' => true, 'violations' => $summary['violations']];

            return ['status' => 'ok', 'source' => 'log', 'records' => $summary['lines'], 'invalid_records' => $summary['invalid_lines']];
        }

        if (! is_file($this->appDir.'/vendor/brf-tech/cognate-laravel/php/src/Audit/LazyLoadingRecorder.php')) {
            throw new RuntimeException('brf-tech/cognate-laravel is not installed in the app, so its tests can\'t record lazy loading.');
        }

        $log = $this->workDir.'/lazy-loading.jsonl';
        file_put_contents($log, '');
        $command = $this->testCommand();
        $this->log('running the test suite with lazy-loading recording: '.implode(' ', $command));
        $result = $this->shell->run($command, $this->appDir, $this->childEnv([LazyLoadingRecorder::ENV => $log]), $this->options->timeout);
        $summary = LazyLoadingRecorder::summarize($log);

        if ($summary['recording_processes'] === 0) {
            throw new RuntimeException('The test run never started the lazy-loading recorder (is Cognate\Audit\LazyLoadingServiceProvider discovered?). Test exit '.$result['exit'].': '.Shell::tail($result['stdout']."\n".$result['stderr'], 8));
        }
        if ($result['exit'] !== 0) {
            $this->error('lazy_loading', 'The test suite exited with '.$result['exit'].'; violations from the tests that ran are included.', 'info');
        }
        $this->lazyLoading = ['recorded' => true, 'violations' => $summary['violations']];

        return ['status' => 'ok', 'source' => 'tests', 'command' => implode(' ', $command), 'test_exit' => $result['exit'], 'records' => $summary['lines'], 'invalid_records' => $summary['invalid_lines']];
    }

    /**
     * @return list<string>
     */
    private function testCommand(): array
    {
        $custom = $this->options->runTests;
        if ($custom !== null && $custom !== '') {
            return ['/bin/sh', '-c', $custom];
        }
        foreach (['vendor/bin/pest', 'vendor/bin/phpunit'] as $runner) {
            if (is_file($this->appDir.'/'.$runner)) {
                return [$this->options->php, $runner];
            }
        }

        return $this->artisan(['test']);
    }

    /**
     * @param string|null $incomplete why the facts can't be used (unusable()), or null
     * @return array<string, mixed>
     */
    private function document(string $source, ?string $incomplete): array
    {
        $types = $this->phpstanFacts['types'] ?? [
            'summary' => [
                'functions' => 0, 'params' => 0, 'params_mixed' => 0, 'returns' => 0, 'returns_mixed' => 0, 'properties' => 0, 'properties_mixed' => 0,
            ],
            'files' => [],
            'symbols' => [],
            'model_properties' => [],
        ];
        $types['models'] = $this->phpstanFacts['models'] ?? [];

        $versions = $this->installedVersions();
        // Only an incomplete file says so; readers refuse it (cognate-gen's facts reader).
        $status = $incomplete !== null ? ['status' => 'incomplete', 'status_reason' => $incomplete] : [];

        return ['schema' => self::SCHEMA] + $status + [
            'generated_at' => gmdate('Y-m-d\TH:i:s\Z'),
            'generator' => [
                'package' => 'brf-tech/cognate-laravel',
                'version' => Cognate::VERSION,
                'php' => $this->phpVersion(),
                'phpstan' => $versions['phpstan/phpstan'] ?? null,
                'larastan' => $versions['larastan/larastan'] ?? null,
                'laravel' => $versions['laravel/framework'] ?? $versions['illuminate/support'] ?? null,
            ],
            'app_root' => $source,
        ] + ($this->sources !== null ? ['sources' => ['roots' => $this->sources['roots'], 'read' => (object) $this->sources['read'], 'other' => (object) $this->sources['other']]] : []) + [
            'types' => $types,
            'laravel' => array_filter([
                'routes' => $this->routes,
                'forward_guard' => $this->forwardGuard,
                'models' => $this->models,
                'providers' => $this->providers,
                'events' => $this->events,
                'mass_assignment' => $this->massAssignment,
                'blade_directives' => $this->bladeDirectives,
                'macros' => $this->macros,
                'http_middleware' => $this->httpMiddleware,
            ], static fn (mixed $v): bool => $v !== null),
            'lazy_loading' => $this->lazyLoading,
            'errors' => $this->errors,
            'stages' => $this->stages,
        ];
    }

    /**
     * @param array<string, mixed> $document
     */
    private function write(array $document): void
    {
        $out = $this->options->out;
        $dir = dirname($out);
        if (! is_dir($dir) && ! @mkdir($dir, 0777, true) && ! is_dir($dir)) {
            throw new RuntimeException('Cannot create '.$dir);
        }
        $json = json_encode($document, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_INVALID_UTF8_SUBSTITUTE | JSON_THROW_ON_ERROR);
        $temporary = $out.'.tmp-'.getmypid();
        if (file_put_contents($temporary, $json."\n") === false || ! rename($temporary, $out)) {
            throw new RuntimeException('Cannot write '.$out);
        }
    }

    /**
     * @param callable(): array<string, mixed> $body
     */
    private function stage(string $name, bool $enabled, callable $body): void
    {
        if (! $enabled || $this->options->skips($name)) {
            $this->stages[$name] = ['status' => 'skipped'];

            return;
        }

        $started = microtime(true);
        try {
            $info = $body();
        } catch (Throwable $e) {
            $this->error($name, $e->getMessage());
            $info = ['status' => 'failed'];
        }
        $info['seconds'] = round(microtime(true) - $started, 2);
        $this->stages[$name] = $info;
    }

    /**
     * @param string|null $detail the failing command's own output (it can hold the work copy's
     *                            paths and timings, so the message itself stays free of it)
     */
    private function error(string $stage, string $message, string $severity = 'error', ?string $subject = null, ?string $detail = null): void
    {
        $error = ['stage' => $stage, 'message' => $message, 'severity' => $severity];
        if ($subject !== null) {
            $error['subject'] = $subject;
        }
        if ($detail !== null && $detail !== '') {
            $error['detail'] = $detail;
        }
        $this->errors[] = $error;
    }

    /**
     * @param list<string> $args
     * @return list<string>
     */
    private function artisan(array $args): array
    {
        return $this->copy->artisan($args);
    }

    /**
     * @param array<string, string> $extra
     * @return array<string, string>
     */
    private function childEnv(array $extra = []): array
    {
        return $this->copy->childEnv($extra);
    }

    /**
     * @return array<string, string>
     */
    private function installedVersions(): array
    {
        return $this->copy->installedVersions();
    }

    private function phpVersion(): string
    {
        return $this->copy->phpVersion();
    }

    private function ensureWorkDir(): void
    {
        if (! is_dir($this->workDir) && ! @mkdir($this->workDir, 0777, true) && ! is_dir($this->workDir)) {
            throw new RuntimeException('Cannot create '.$this->workDir);
        }
        $this->workDir = rtrim(str_replace('\\', '/', (string) realpath($this->workDir)), '/');
        if ($this->workDir === $this->appDir || str_starts_with($this->workDir.'/', $this->appDir.'/')) {
            throw new RuntimeException('With --in-place, --work-dir must be outside the app.');
        }
    }

    /**
     * The hashes of the app's files, by which the generators see that these facts are out of date
     * (Sources). The booted copy says which files the facts depend on, as a console command and as
     * a web request start it; the hashes are of the app itself, since the copy's composer.json and
     * composer.lock have the audit packages. A failure is an error: the generators can't check
     * the facts then, and say so.
     */
    private function sourceHashes(string $source): array
    {
        $classes = $this->workDir.'/sources-classes.json';
        file_put_contents($classes, json_encode($this->modelClasses()['classes'], JSON_THROW_ON_ERROR));
        $read = [];
        foreach (['console', 'web'] as $as) {
            $result = $this->shell->run([...$this->copy->script(__DIR__.'/source-files.php'), $classes, $as], $this->appDir, $this->childEnv(), 600);
            $files = $result['exit'] === 0 ? self::decodeJson($result['stdout'], '[') : null;
            if (! is_array($files)) {
                throw new RuntimeException('listing the files the facts were taken from failed (exit '.$result['exit'].'): '.Shell::tail($result['stderr'] !== '' ? $result['stderr'] : $result['stdout'], 6));
            }
            $read = [...$read, ...array_filter($files, 'is_string')];
        }
        foreach ([$this->appDir.'/database/migrations', ...$this->migrationDirectories()] as $directory) {
            foreach (glob($directory.'/*.php') ?: [] as $file) {
                $read[] = $this->relative($file);
            }
        }
        $roots = array_map(fn (string $path): string => $this->relative($path), $this->analysisPaths());
        $this->sources = Sources::of($source, array_values(array_unique($read)), $roots);

        return ['status' => 'ok', 'read' => count($this->sources['read']), 'other' => count($this->sources['other'])];
    }

    private function insideApp(string $path): ?string
    {
        $real = realpath($path);
        if ($real === false) {
            return null;
        }
        $real = str_replace('\\', '/', $real);
        $root = str_replace('\\', '/', (string) realpath($this->appDir));
        if ($real === $root) {
            return '.';
        }
        if (! str_starts_with($real, $root.'/')) {
            return null;
        }
        $relative = substr($real, strlen($root) + 1);

        return $relative === 'vendor' || str_starts_with($relative, 'vendor/') ? null : $relative;
    }

    private function relative(string $path): string
    {
        $root = rtrim($this->appDir, '/').'/';

        return str_starts_with($path, $root) ? substr($path, strlen($root)) : $path;
    }

    /**
     * Decodes the first JSON value that starts with $open, keeping `{}` and `[]` apart.
     */
    private static function decodeJson(string $output, string $open): mixed
    {
        $offset = 0;
        while (($position = strpos($output, $open, $offset)) !== false) {
            $decoded = json_decode(trim(substr($output, $position)));
            if ($decoded !== null || json_last_error() === JSON_ERROR_NONE) {
                return $decoded;
            }
            $offset = $position + 1;
        }

        return null;
    }

    public static function packageRoot(): string
    {
        return CopySetup::packageRoot();
    }

    private function log(string $message): void
    {
        if (! $this->options->quiet) {
            fwrite(STDERR, '[cognate-facts] '.$message."\n");
        }
    }
}
