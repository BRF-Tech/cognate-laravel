<?php

declare(strict_types=1);

namespace Cognate\Audit\Facts;

use stdClass;

/**
 * The tenant half of the work copy's schema (cognate-facts).
 *
 * Tenancy packages (stancl/tenancy and the like) keep the tenant tables' migrations in a directory
 * of their own and run them into each tenant's database; `php artisan migrate` never runs them. In
 * the work copy's database those tables don't exist, so `model:show` gives the models on them no
 * columns and no casts. cognate-facts migrates them into a second SQLite database and shows every
 * model once more against it. This class holds the rules that need no Laravel: where the tenant
 * migrations are, which side a model is known to be on, and which of the two results it keeps.
 */
final class TenantSchema
{
    /** Where tenant migrations conventionally live, relative to the app root. */
    public const CONVENTIONAL = [
        'database/tenant',
        'database/migrations/tenant',
        'Modules/*/database/migrations/tenant',
        'Modules/*/Database/Migrations/Tenant',
    ];

    /** The connection stancl/tenancy gives a tenant's database (its TenantConnection trait). */
    public const TENANT_CONNECTION = 'tenant';

    /**
     * The tenant migration directories: the tenancy config's `migration_parameters.--path` when
     * one of its paths exists, else the conventional directories. Paths inside the app come back
     * relative to it.
     *
     * @param list<string> $configured absolute paths, from the booted app's config
     * @return array{from: 'tenancy_config'|'directories', directories: list<string>}
     */
    public static function directories(string $appDir, array $configured): array
    {
        $root = rtrim(str_replace('\\', '/', $appDir), '/');
        $found = [];
        foreach ($configured as $path) {
            $path = rtrim(str_replace('\\', '/', $path), '/');
            if ($path !== '' && (is_dir($path) || (is_file($path) && str_ends_with($path, '.php')))) {
                $found[] = self::relative($root, $path);
            }
        }
        if ($found !== []) {
            $found = array_values(array_unique($found));
            sort($found, SORT_STRING);

            return ['from' => 'tenancy_config', 'directories' => $found];
        }
        foreach (self::CONVENTIONAL as $pattern) {
            foreach (glob($root.'/'.$pattern, GLOB_ONLYDIR) ?: [] as $directory) {
                $found[] = self::relative($root, str_replace('\\', '/', $directory));
            }
        }
        $found = array_values(array_unique($found));
        sort($found, SORT_STRING);

        return ['from' => 'directories', 'directories' => $found];
    }

    /**
     * The migration files of those directories, in the order Laravel's migrator runs them: by
     * migration name (the file name without `.php`) across every directory.
     *
     * @param list<string> $directories relative to the app root, or absolute (a file is taken as it is)
     * @return list<string> relative to the app root where inside it
     */
    public static function files(string $appDir, array $directories): array
    {
        $root = rtrim(str_replace('\\', '/', $appDir), '/');
        $files = [];
        foreach ($directories as $directory) {
            $absolute = str_starts_with($directory, '/') || preg_match('#^[A-Za-z]:/#', $directory) === 1 ? $directory : $root.'/'.$directory;
            $paths = str_ends_with($absolute, '.php') ? [$absolute] : (glob($absolute.'/*_*.php') ?: []);
            foreach ($paths as $path) {
                $files[basename($path, '.php')] = self::relative($root, str_replace('\\', '/', $path));
            }
        }
        ksort($files, SORT_STRING);

        return array_values($files);
    }

    /**
     * The side a model is known to be on, from the tenancy facts (tenancy.php): central when the
     * tenancy config names it as its tenant or domain model, or when its connection is the
     * config's central connection (an explicit `$connection`, or a trait like stancl's
     * CentralConnection); tenant when its connection is the tenant connection. Otherwise unknown.
     *
     * @param array<string, mixed>|null $tenancy
     * @return array{0: 'central'|'tenant'|null, 1: 'tenancy_config'|'connection'|null}
     */
    public static function side(string $class, ?array $tenancy): array
    {
        if ($tenancy === null) {
            return [null, null];
        }
        $class = ltrim($class, '\\');
        foreach ((array) ($tenancy['central_models'] ?? []) as $central) {
            if (is_string($central) && ltrim($central, '\\') === $class) {
                return ['central', 'tenancy_config'];
            }
        }
        $connection = $tenancy['connections'][$class] ?? null;
        if (is_string($connection) && $connection !== '') {
            $centralConnection = $tenancy['central_connection'] ?? null;
            if (is_string($centralConnection) && $connection === $centralConnection) {
                return ['central', 'connection'];
            }
            if ($connection === self::TENANT_CONNECTION) {
                return ['tenant', 'connection'];
            }
        }

        return [null, null];
    }

    /**
     * Which `model:show` result a model's entry keeps: the known side's, when that pass showed the
     * model; otherwise the one whose table has more columns, a tie going to central; a model only
     * one pass showed keeps that one. `conflict` is set when both passes found the table with
     * different columns.
     *
     * @param 'central'|'tenant'|null $known
     * @return array{schema: 'central'|'tenant'|null, by: string|null, conflict: array{central: list<string>, tenant: list<string>}|null}
     */
    public static function pick(?string $known, ?string $knownBy, ?stdClass $central, ?stdClass $tenant): array
    {
        $centralColumns = self::columns($central);
        $tenantColumns = self::columns($tenant);
        $conflict = null;
        if ($centralColumns !== [] && $tenantColumns !== []) {
            $a = $centralColumns;
            $b = $tenantColumns;
            sort($a, SORT_STRING);
            sort($b, SORT_STRING);
            if ($a !== $b) {
                $conflict = ['central' => $centralColumns, 'tenant' => $tenantColumns];
            }
        }

        [$schema, $by] = match (true) {
            $central === null && $tenant === null => [null, null],
            $known === 'central' && $central !== null => ['central', $knownBy],
            $known === 'tenant' && $tenant !== null => ['tenant', $knownBy],
            $tenant === null => ['central', 'shown'],
            $central === null => ['tenant', 'shown'],
            count($tenantColumns) > count($centralColumns) => ['tenant', 'columns'],
            default => ['central', 'columns'],
        };

        return ['schema' => $schema, 'by' => $by, 'conflict' => $conflict];
    }

    /**
     * The table's columns in a `model:show --json` result: the attributes with a type. Virtual
     * attributes (accessors, `Attribute` methods) have none.
     *
     * @return list<string>
     */
    public static function columns(?stdClass $shown): array
    {
        $columns = [];
        foreach ((array) ($shown->attributes ?? []) as $attribute) {
            if (is_object($attribute) && ($attribute->type ?? null) !== null && is_string($attribute->name ?? null)) {
                $columns[] = $attribute->name;
            }
        }

        return $columns;
    }

    /**
     * The path relative to the app root when it is inside it. Both are resolved first when they
     * exist: the booted app's paths come from a resolved `__DIR__`, the work directory may not be.
     */
    private static function relative(string $root, string $path): string
    {
        $realRoot = realpath($root);
        $realPath = realpath($path);
        if ($realRoot !== false && $realPath !== false) {
            $root = rtrim(str_replace('\\', '/', $realRoot), '/');
            $path = str_replace('\\', '/', $realPath);
        }

        return str_starts_with($path, $root.'/') ? substr($path, strlen($root) + 1) : $path;
    }
}
