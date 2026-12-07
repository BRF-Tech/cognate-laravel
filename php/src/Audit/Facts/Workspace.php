<?php

declare(strict_types=1);

namespace Cognate\Audit\Facts;

use RuntimeException;

/**
 * The isolated copy the audit (cognate-facts) and the differential harness (cognate-diff) run in.
 * The app directory itself is only read.
 *
 * Not copied: `.git`, `node_modules`, `storage/` (recreated empty), every `.env*` file,
 * `auth.json`, cached `bootstrap/cache/*.php` (a cached config can hold real
 * credentials), SQLite database files, `public/hot` (the Vite dev server's marker: production
 * has none) and `public/storage`, and `vendor/` unless asked for. The built assets
 * (`public/build`, Vite's manifest included) are copied when the app has them, as production
 * serves them. Symlinks are copied only when they are relative and stay inside the app; others
 * are skipped.
 *
 * Nothing is ever deleted. A work directory that already exists must carry the
 * marker file this class writes, so the tool never writes into a directory it didn't create.
 */
final class Workspace
{
    public const MARKER = '.cognate-facts-workdir';

    public const DATABASE = 'database/cognate-facts.sqlite';

    /**
     * Marker files Cognate writes into work directories and copies. Never copied from a source
     * tree: a replay marker (`.cognate-diff-replay`) must only ever exist in a copy cognate-diff made.
     */
    public const NEVER_COPIED_MARKERS = [self::MARKER, '.cognate-diff-workdir', '.cognate-diff-replay'];

    private const ALWAYS_EXCLUDED_NAMES = ['.git', '.svn', '.hg', 'node_modules', '.idea', '.vscode'];

    private const ROOT_EXCLUDES = ['storage', '.claude', '.phpunit.cache', '.phpunit.result.cache', 'public/hot', 'public/storage'];

    private const STORAGE_DIRS = [
        'storage/app/public',
        'storage/app/private',
        'storage/framework/cache/data',
        'storage/framework/sessions',
        'storage/framework/views',
        'storage/framework/testing',
        'storage/logs',
        'bootstrap/cache',
    ];

    public readonly string $source;

    public readonly string $workDir;

    public readonly string $appDir;

    /** The tree being copied; a symlink may point anywhere inside it. */
    private string $copyRoot = '';

    /** @var array{files: int, unchanged: int, dirs: int, symlinks: int, excluded: int, skipped_symlinks: list<string>} */
    private array $stats;

    /**
     * @param list<string> $excludes extra fnmatch() patterns on paths relative to the app root
     * @param string $marker the marker file that proves a work directory is ours
     * @param string $database the copy's SQLite file, relative to the copy
     * @param array<string, string> $envOverrides more `.env` values, written after the defaults
     */
    public function __construct(
        string $source,
        string $workDir,
        private readonly array $excludes = [],
        private readonly string $marker = self::MARKER,
        private readonly string $database = self::DATABASE,
        private readonly array $envOverrides = [],
    ) {
        $real = realpath($source);
        if ($real === false || ! is_dir($real)) {
            throw new RuntimeException('Not a directory: '.$source);
        }
        $this->source = rtrim(str_replace('\\', '/', $real), '/');
        $this->workDir = self::absolute($workDir);
        $this->appDir = $this->workDir.'/app';
        $this->resetStats();
    }

    public static function defaultWorkDir(string $source): string
    {
        $real = realpath($source);
        $name = preg_replace('/[^A-Za-z0-9_.-]/', '-', basename($real !== false ? $real : $source)) ?: 'app';

        return rtrim(str_replace('\\', '/', sys_get_temp_dir()), '/').'/cognate-facts/'.$name.'-'.substr(sha1((string) $real), 0, 10);
    }

    /**
     * @return array<string, mixed> what was done, for the `stages.setup` section
     */
    public function prepare(bool $withVendor): array
    {
        $this->claimWorkDir();
        $this->resetStats();
        $this->ensureDir($this->appDir);
        $this->copyRoot = $this->source;
        $this->copyTree($this->source, $this->appDir, '', $withVendor);

        foreach (self::STORAGE_DIRS as $dir) {
            $this->ensureDir($this->appDir.'/'.$dir);
        }

        $database = $this->appDir.'/'.$this->database;
        $this->ensureDir(dirname($database));
        // Fresh, empty SQLite file on every run (our own file in our own work directory).
        file_put_contents($database, '');

        $example = $this->source.'/.env.example';
        $env = EnvFile::build(is_file($example) ? (string) file_get_contents($example) : null, $database, $this->envOverrides);
        file_put_contents($this->appDir.'/.env', $env['contents']);

        return [
            'copied_files' => $this->stats['files'],
            'unchanged_files' => $this->stats['unchanged'],
            'excluded_entries' => $this->stats['excluded'],
            'symlinks' => $this->stats['symlinks'],
            'skipped_symlinks' => $this->stats['skipped_symlinks'],
            'env_from_example' => is_file($example),
            'env_keys' => count($env['keys']),
            'env_values_blanked' => $env['blanked'],
            'env_key_names' => $env['keys'],
        ];
    }

    /**
     * Copies a vendor/ directory into the work copy (when `composer install` can't run):
     * the app's own, or another checkout's of the same app (--vendor-from).
     *
     * @return array{files: int, unchanged: int}
     */
    public function copyVendor(?string $from = null): array
    {
        $vendor = $from !== null ? rtrim(str_replace('\\', '/', (string) realpath($from)), '/') : $this->source.'/vendor';
        if (! is_file($vendor.'/autoload.php') || ! is_file($vendor.'/composer/installed.json')) {
            throw new RuntimeException('Not a complete Composer vendor directory (no autoload.php or composer/installed.json): '.($from ?? $vendor));
        }
        $this->resetStats();
        $this->ensureDir($this->appDir.'/vendor');
        $this->copyRoot = $vendor;
        $this->copyTree($vendor, $this->appDir.'/vendor', 'vendor', true);

        return ['files' => $this->stats['files'], 'unchanged' => $this->stats['unchanged']];
    }

    public function sourceHasVendor(): bool
    {
        return is_file($this->source.'/vendor/autoload.php') && is_file($this->source.'/vendor/composer/installed.json');
    }

    private function claimWorkDir(): void
    {
        $work = $this->workDir;
        if ($work === '' || $work === '/' || preg_match('#^[A-Za-z]:/?$#', $work) === 1) {
            throw new RuntimeException('Refusing to use '.$work.' as the work directory.');
        }
        if ($work === $this->source || str_starts_with($work.'/', $this->source.'/') || str_starts_with($this->source.'/', $work.'/')) {
            throw new RuntimeException('The work directory must be outside the app, and the app outside the work directory: '.$work);
        }
        if (is_dir($work)) {
            $entries = array_diff(scandir($work) ?: [], ['.', '..']);
            if ($entries !== [] && ! is_file($work.'/'.$this->marker)) {
                throw new RuntimeException('The work directory '.$work.' is not empty and was not created by '.ltrim($this->marker, '.').' (no '.$this->marker.' file). Pick another --work-dir.');
            }
        } elseif (file_exists($work)) {
            throw new RuntimeException('The work directory path exists and is not a directory: '.$work);
        }

        $this->ensureDir($work);
        file_put_contents($work.'/'.$this->marker, ltrim($this->marker, '.')."\nsource: ".$this->source."\n");
    }

    private function copyTree(string $from, string $to, string $relative, bool $withVendor): void
    {
        $entries = scandir($from);
        if ($entries === false) {
            return;
        }

        foreach ($entries as $name) {
            if ($name === '.' || $name === '..') {
                continue;
            }
            $path = $from.'/'.$name;
            $target = $to.'/'.$name;
            $rel = $relative === '' ? $name : $relative.'/'.$name;
            $isLink = is_link($path);
            $isDir = ! $isLink && is_dir($path);

            if ($this->isExcluded($rel, $name, $isDir, $withVendor)) {
                $this->stats['excluded']++;

                continue;
            }

            if ($isLink) {
                $this->copySymlink($path, $target, $rel);

                continue;
            }
            if ($isDir) {
                $this->ensureDir($target);
                $this->stats['dirs']++;
                $this->copyTree($path, $target, $rel, $withVendor);

                continue;
            }
            if (! is_file($path)) {
                continue;
            }

            $size = filesize($path);
            $mtime = filemtime($path);
            if (is_file($target) && ! is_link($target) && filesize($target) === $size && filemtime($target) === $mtime) {
                $this->stats['unchanged']++;

                continue;
            }
            if (is_link($target)) {
                throw new RuntimeException('Refusing to write through a symlink in the work copy: '.$target);
            }
            if (! copy($path, $target)) {
                throw new RuntimeException('Cannot copy '.$rel);
            }
            if ($mtime !== false) {
                @touch($target, $mtime);
            }
            if (is_executable($path)) {
                @chmod($target, (fileperms($path) ?: 0644) & 0777);
            }
            $this->stats['files']++;
        }
    }

    private function isExcluded(string $rel, string $name, bool $isDir, bool $withVendor): bool
    {
        if ($rel === 'vendor') {
            return ! $withVendor;
        }
        $inVendor = str_starts_with($rel, 'vendor/');

        if (in_array($name, self::ALWAYS_EXCLUDED_NAMES, true)) {
            return true;
        }
        if ($name === '.env' || str_starts_with($name, '.env.')) {
            return true;
        }
        if ($inVendor) {
            return false;
        }
        if ($isDir && $name === 'vendor') {
            return true;
        }
        if ($name === 'auth.json' || in_array($name, self::NEVER_COPIED_MARKERS, true)) {
            return true;
        }
        if (in_array($rel, self::ROOT_EXCLUDES, true)) {
            return true;
        }
        if (str_starts_with($rel, 'bootstrap/cache/') && str_ends_with($name, '.php')) {
            return true;
        }
        if (preg_match('/\.(sqlite|sqlite3|sqlite-journal|sqlite-wal|sqlite-shm|db)$/i', $name) === 1) {
            return true;
        }
        foreach ($this->excludes as $pattern) {
            if (fnmatch($pattern, $rel)) {
                return true;
            }
        }

        return false;
    }

    private function copySymlink(string $path, string $target, string $rel): void
    {
        $link = readlink($path);
        $resolved = realpath($path);
        $absolute = $link !== false && (str_starts_with($link, '/') || str_starts_with($link, '\\') || preg_match('#^[A-Za-z]:[\\\\/]#', $link) === 1);
        $inside = $resolved !== false && str_starts_with(str_replace('\\', '/', $resolved).'/', $this->copyRoot.'/');

        if ($link === false || $absolute || ! $inside) {
            if (count($this->stats['skipped_symlinks']) < 50) {
                $this->stats['skipped_symlinks'][] = $rel;
            }

            return;
        }
        if (! file_exists($target) && ! is_link($target)) {
            @symlink($link, $target);
        }
        $this->stats['symlinks']++;
    }

    private function ensureDir(string $dir): void
    {
        if (! is_dir($dir) && ! @mkdir($dir, 0777, true) && ! is_dir($dir)) {
            throw new RuntimeException('Cannot create directory '.$dir);
        }
    }

    private function resetStats(): void
    {
        $this->stats = ['files' => 0, 'unchanged' => 0, 'dirs' => 0, 'symlinks' => 0, 'excluded' => 0, 'skipped_symlinks' => []];
    }

    private static function absolute(string $path): string
    {
        $path = str_replace('\\', '/', $path);
        if (! str_starts_with($path, '/') && preg_match('#^[A-Za-z]:/#', $path) !== 1) {
            $path = str_replace('\\', '/', (string) getcwd()).'/'.$path;
        }
        $parts = [];
        foreach (explode('/', $path) as $i => $part) {
            if ($part === '' && $i > 0 || $part === '.') {
                continue;
            }
            if ($part === '..') {
                array_pop($parts);

                continue;
            }
            $parts[] = $part;
        }
        $normalized = implode('/', $parts);

        return $normalized === '' ? '/' : (str_starts_with($path, '/') && ! str_starts_with($normalized, '/') ? '/'.$normalized : $normalized);
    }
}
