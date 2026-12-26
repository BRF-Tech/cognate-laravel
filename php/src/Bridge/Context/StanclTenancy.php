<?php

declare(strict_types=1);

namespace Cognate\Bridge\Context;

use Illuminate\Contracts\Config\Repository as Config;
use Cognate\Bridge\BridgeException;

/**
 * The `tenant` context for stancl/tenancy (v3): `tenancy()->initialize($tenant)` before a call,
 * `tenancy()->end()` after it, so the tenant's bootstrappers (database, cache, filesystem,
 * queue) apply to the call exactly as they do in the app's own tenant routes.
 *
 * Resolves tenants by `id` and by `domain` (the tenancy domain model). Other keys, such as an API
 * key or a launch token, are the app's own ContextResolver classes.
 *
 * describe() tells Rust where the tenant's data lives: `schema` with the PostgreSQL schema
 * manager (one schema per tenant in one database), else `database`; plus `driver` and the
 * template `connection` name, and `own_connection`: whether the tenant has connection settings of
 * its own. Never the settings themselves: stancl may keep a username, a password or a host.
 *
 * The package isn't a dependency of brf-tech/cognate-laravel: this class is only loaded when an app lists
 * it in `cognate-bridge.contexts`.
 */
final class StanclTenancy implements ContextInitializer
{
    public function __construct(private readonly Config $config)
    {
    }

    public function resolve(string $by, string $value): ?string
    {
        return match ($by) {
            'id' => $this->find($value) === null ? null : $value,
            'domain' => $this->byDomain($value),
            default => throw new BridgeException(422, 'context_key_unknown', 'The tenant context resolves by `id` and `domain`; add a ContextResolver for other keys.'),
        };
    }

    public function enter(string $id): void
    {
        $tenant = $this->find($id);
        if ($tenant === null) {
            throw new ContextNotFound;
        }

        tenancy()->initialize($tenant);
    }

    public function leave(): void
    {
        tenancy()->end();
    }

    public function describe(string $id): array
    {
        $tenant = $this->find($id);
        if ($tenant === null) {
            throw new ContextNotFound;
        }

        $data = [];
        if (method_exists($tenant, 'database')) {
            $database = $tenant->database();
            $connection = (string) $database->getTemplateConnectionName();
            $driver = $this->config->get("database.connections.{$connection}.driver");
            $data['driver'] = is_string($driver) ? $driver : null;
            $data['connection'] = $connection;
            $name = (string) $database->getName();
            if ($this->usesSchemas($database)) {
                $data['schema'] = $name;
            } else {
                $data['database'] = $name;
            }
            // `tenancy_db_*` on the tenant, beside the name and the template: another server or login.
            // Left out when stancl can't tell: a MySQL tenant is then refused, not looked for here.
            if (method_exists($database, 'tenantConfig')) {
                $data['own_connection'] = $database->tenantConfig() !== [];
            }
        }

        return $data;
    }

    private function find(string $id): ?object
    {
        $tenant = tenancy()->find($id);

        return is_object($tenant) ? $tenant : null;
    }

    private function byDomain(string $domain): ?string
    {
        $model = $this->config->get('tenancy.domain_model');
        if (! is_string($model) || ! class_exists($model)) {
            return null;
        }
        $record = $model::query()->where('domain', $domain)->first();
        $tenantId = $record?->getAttribute('tenant_id');

        return $tenantId === null ? null : (string) $tenantId;
    }

    /**
     * Whether the tenant's database manager keeps tenants as PostgreSQL schemas.
     */
    private function usesSchemas(object $database): bool
    {
        try {
            $manager = $database->manager();
        } catch (\Throwable) {
            return false;
        }

        return str_ends_with($manager::class, 'PostgreSQLSchemaManager');
    }
}
