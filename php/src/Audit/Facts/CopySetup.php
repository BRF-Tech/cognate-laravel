<?php

declare(strict_types=1);

namespace Cognate\Audit\Facts;

use Closure;
use RuntimeException;

/**
 * Installs an isolated copy of an app made by Workspace: its vendor/ directory, packages
 * added with `composer require --dev` (brf-tech/cognate-laravel from this checkout through a path
 * repository), package discovery, and the environment of every child process.
 *
 * Shared by `cognate-facts` and `cognate-diff record`. Nothing here touches the app directory
 * itself; every command runs in the copy.
 */
final class CopySetup
{
    /** The directory Composer and artisan run in (the copy, or the app with --in-place). */
    public string $appDir = '';

    /** @var list<string> keys of the generated .env, removed from the children's environment */
    public array $envKeys = [];

    /** vendor/ was copied, not installed: every locked package is already in place. */
    public bool $vendorCopied = false;

    /** @var list<string> repositories left out of the copy's composer.json */
    public array $droppedRepositories = [];

    /**
     * @param Closure(string): void $log progress messages
     * @param Closure(string, string): void $error (message, severity) for errors and warnings
     * @param list<string> $dropEnv more environment variables the children must not inherit
     */
    public function __construct(
        private readonly Shell $shell,
        private readonly string $php,
        private readonly ?string $composer,
        private readonly Closure $log,
        private readonly Closure $error,
        private readonly array $dropEnv = [],
    ) {}

    /**
     * Fills the copy's vendor/: `--vendor-from`, a copy of the app's own, or
     * `composer install --no-scripts` (falling back to the app's vendor/ in mode `auto`).
     */
    public function installVendor(Workspace $workspace, string $mode, ?string $vendorFrom, bool $copyVendor): string
    {
        $vendor = $this->doInstallVendor($workspace, $mode, $vendorFrom, $copyVendor);
        $this->vendorCopied = str_starts_with($vendor, 'copied');

        return $vendor;
    }

    private function doInstallVendor(Workspace $workspace, string $mode, ?string $vendorFrom, bool $copyVendor): string
    {
        if ($vendorFrom !== null) {
            ($this->log)('copying vendor/ from '.$vendorFrom);
            $workspace->copyVendor($vendorFrom);

            return 'copied:'.$vendorFrom;
        }
        if ($copyVendor) {
            ($this->log)('copying the app\'s vendor/');
            $workspace->copyVendor();

            return 'copied';
        }

        ($this->log)('composer install (no scripts)');
        $result = $this->composer(['install', '--no-scripts', '--no-interaction', '--no-progress', '--prefer-dist']);
        if ($result['exit'] === 0) {
            return 'installed';
        }

        $message = 'composer install failed: '.Shell::tail($result['stderr'] !== '' ? $result['stderr'] : $result['stdout'], 8);
        if ($mode === 'auto' && $workspace->sourceHasVendor()) {
            ($this->error)($message, 'warning');
            ($this->log)('composer install failed; copying the app\'s vendor/ instead');
            $workspace->copyVendor();

            return 'copied';
        }

        throw new RuntimeException($message);
    }

    /**
     * `composer require --dev` in the copy; brf-tech/cognate-laravel comes from this package's own
     * directory through a path repository. Returns whether --with-all-dependencies was needed.
     */
    public function requirePackage(string $package, string $cognateVersion): bool
    {
        if (str_starts_with($package, 'brf-tech/cognate-laravel:')) {
            $repository = json_encode([
                'type' => 'path',
                'url' => self::packageRoot(),
                'options' => ['symlink' => true, 'versions' => ['brf-tech/cognate-laravel' => $cognateVersion]],
            ], JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR);
            $config = $this->composer(['config', 'repositories.cognate-local', $repository]);
            if ($config['exit'] !== 0) {
                throw new RuntimeException('composer config (path repository for brf-tech/cognate-laravel) failed: '.Shell::tail($config['stderr'], 5));
            }
        }

        ($this->log)('composer require --dev '.$package);
        $base = ['require', '--dev', '--no-scripts', '--no-interaction', '--no-progress', '--prefer-dist'];
        $result = $this->composer([...$base, $package]);
        if ($result['exit'] !== 0 && ($dropped = $this->dropCredentialRepositories($result['stderr']."\n".$result['stdout'])) !== []) {
            ($this->error)(sprintf(
                'composer require %s: %s needs credentials. vendor/ was copied, so nothing has to be downloaded from it; it is left out of the work copy\'s composer.json.',
                $package,
                implode(', ', $dropped),
            ), 'warning');
            $result = $this->composer([...$base, $package]);
        }
        if ($result['exit'] === 0) {
            return false;
        }

        ($this->error)('composer require '.$package.' without updating locked packages failed; retrying with --with-all-dependencies: '.Shell::tail($result['stderr'], 6), 'warning');
        $result = $this->composer([...$base, '--with-all-dependencies', $package]);
        if ($result['exit'] !== 0) {
            $laravel = $this->installedVersions()['laravel/framework'] ?? null;
            throw new RuntimeException('composer require '.$package.' failed'.($laravel !== null ? ' (the app is on Laravel '.$laravel.')' : '').': '.Shell::tail($result['stderr'] !== '' ? $result['stderr'] : $result['stdout'], 10));
        }

        return true;
    }

    /**
     * When Composer stopped at a repository that needs credentials (a private Composer
     * repository such as Filament's) and vendor/ was copied, the copy's composer.json stops
     * listing that repository: the locked packages from it are already installed, and a
     * partial update takes them from the lock. Credentials are never looked for.
     *
     * @return list<string> the repository URLs left out
     */
    private function dropCredentialRepositories(string $output): array
    {
        if (! $this->vendorCopied) {
            return [];
        }
        // Symfony Console wraps the message inside a padded box, sometimes mid-word.
        $flat = preg_replace('/\s+/', '', $output) ?? '';
        if (preg_match("/The'(https?:\\/\\/[^']+)'URLrequired?authentication/", $flat, $m) !== 1) {
            return [];
        }
        $host = parse_url($m[1], PHP_URL_HOST);
        $file = $this->appDir.'/composer.json';
        $json = json_decode((string) file_get_contents($file), true);
        if (! is_string($host) || ! is_array($json) || ! is_array($json['repositories'] ?? null)) {
            return [];
        }

        $dropped = [];
        foreach ($json['repositories'] as $key => $repository) {
            $url = is_array($repository) ? (string) ($repository['url'] ?? '') : '';
            if ($url !== '' && parse_url($url, PHP_URL_HOST) === $host) {
                $dropped[] = $url;
                unset($json['repositories'][$key]);
            }
        }
        if ($dropped === []) {
            return [];
        }
        if (array_filter(array_keys($json['repositories']), 'is_string') === []) {
            $json['repositories'] = array_values($json['repositories']);
        }
        if ($json['repositories'] === []) {
            unset($json['repositories']);
        }
        file_put_contents($file, json_encode($json, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR)."\n");
        $this->droppedRepositories = [...$this->droppedRepositories, ...$dropped];

        return $dropped;
    }

    public function discoverPackages(): void
    {
        $result = $this->shell->run($this->artisan(['package:discover']), $this->appDir, $this->childEnv(), 600);
        if ($result['exit'] !== 0) {
            ($this->error)('php artisan package:discover failed: '.Shell::tail($result['stderr'] !== '' ? $result['stderr'] : $result['stdout'], 8), 'warning');
        }
    }

    /**
     * @param list<string> $args
     * @return array{exit: int, stdout: string, stderr: string, timed_out: bool, seconds: float}
     */
    public function composer(array $args): array
    {
        return $this->shell->run([...$this->composerCommand(), ...$args], $this->appDir, $this->childEnv(['COMPOSER_NO_INTERACTION' => '1']), 1800);
    }

    /**
     * @return list<string>
     */
    private function composerCommand(): array
    {
        $composer = $this->composer;
        if ($composer === null) {
            foreach (explode(PATH_SEPARATOR, (string) getenv('PATH')) as $dir) {
                foreach (['composer', 'composer.phar'] as $name) {
                    if ($dir !== '' && is_file($dir.'/'.$name)) {
                        $composer = $dir.'/'.$name;
                        break 2;
                    }
                }
            }
        }
        if ($composer === null) {
            throw new RuntimeException('Composer not found on PATH; pass --composer.');
        }

        // Run Composer with the same PHP as everything else, so the platform check matches.
        $head = (string) @file_get_contents($composer, false, null, 0, 64);
        if (str_ends_with($composer, '.phar') || str_contains($head, 'php') || str_starts_with($head, '<?php')) {
            return [$this->php, $composer];
        }

        return [$composer];
    }

    /**
     * @param list<string> $args
     * @return list<string>
     */
    public function artisan(array $args): array
    {
        return [$this->php, '-d', 'display_errors=stderr', '-d', 'memory_limit=2G', 'artisan', ...$args, '--no-ansi', '--no-interaction'];
    }

    /**
     * A PHP script of this package, run in the app's directory with the same PHP and settings
     * as artisan.
     *
     * @return list<string>
     */
    public function script(string $path): array
    {
        return [$this->php, '-d', 'display_errors=stderr', '-d', 'memory_limit=2G', $path];
    }

    /**
     * The children's environment: ours, minus every key the generated .env sets
     * (Laravel doesn't let .env override a real environment variable).
     *
     * @param array<string, string> $extra
     * @return array<string, string>
     */
    public function childEnv(array $extra = []): array
    {
        $env = getenv();
        foreach ($this->envKeys as $key) {
            unset($env[$key]);
        }
        unset($env['COMPOSER']);
        foreach ($this->dropEnv as $key) {
            unset($env[$key]);
        }

        return array_merge($env, $extra);
    }

    /**
     * @return array<string, string>
     */
    public function installedVersions(): array
    {
        $file = $this->appDir.'/vendor/composer/installed.json';
        if ($this->appDir === '' || ! is_file($file)) {
            return [];
        }
        $installed = json_decode((string) file_get_contents($file), true);
        $packages = $installed['packages'] ?? $installed;
        $versions = [];
        foreach (is_array($packages) ? $packages : [] as $package) {
            if (isset($package['name'], $package['version'])) {
                $versions[$package['name']] = ltrim((string) $package['version'], 'v');
            }
        }

        return $versions;
    }

    /**
     * The version of the PHP binary the children run with.
     */
    public function phpVersion(): string
    {
        if (realpath($this->php) === realpath(PHP_BINARY)) {
            return PHP_VERSION;
        }
        $result = $this->shell->run([$this->php, '-r', 'echo PHP_VERSION;'], (string) getcwd(), null, 30);

        return trim($result['stdout']);
    }

    /**
     * The root of this Composer package (the directory with composer.json).
     */
    public static function packageRoot(): string
    {
        return rtrim(str_replace('\\', '/', dirname(__DIR__, 4)), '/');
    }
}
