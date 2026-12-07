<?php

declare(strict_types=1);

namespace Cognate\Bridge\Peer;

use Illuminate\Contracts\Auth\Authenticatable;

/**
 * How PeerClient makes one call to a package host: what the host's schema says of the method
 * (its schema digest, its budget, whether it is idempotent, names a user, runs in the caller's
 * tenant, touches the database) and what the caller adds (an Idempotency-Key, a user, a tenant).
 * Generated stubs build them; every method returns a changed copy.
 */
final class PeerOptions
{
    public ?string $schema = null;

    public ?int $timeoutMs = null;

    public bool $idempotent = false;

    public ?string $idempotencyKey = null;

    /** `none`, `optional` or `required`: whether the call carries a user. */
    public string $actingAs = 'none';

    public ?Authenticatable $user = null;

    public ?string $guard = null;

    public bool $needsTenant = false;

    public ?string $tenant = null;

    /** @var array<string, mixed> */
    public array $tenantData = [];

    /** `none`, `read` or `write`: whether the package touches the app's database. */
    public string $db = 'none';

    public static function schema(string $digest): self
    {
        return (new self)->withSchema($digest);
    }

    /**
     * The schema digest the call was generated from, sent as X-Cognate-Bridge-Schema: the host refuses
     * the call when its schema differs.
     */
    public function withSchema(string $digest): self
    {
        $copy = clone $this;
        $copy->schema = $digest;

        return $copy;
    }

    public function timeoutMs(int $milliseconds): self
    {
        $copy = clone $this;
        $copy->timeoutMs = max(1, $milliseconds);

        return $copy;
    }

    public function idempotent(bool $idempotent = true): self
    {
        $copy = clone $this;
        $copy->idempotent = $idempotent;

        return $copy;
    }

    public function idempotencyKey(string $key): self
    {
        $copy = clone $this;
        $copy->idempotencyKey = $key;

        return $copy;
    }

    /**
     * Whether the call names a user: `required` (refused without one), `optional`, or `none` (a
     * user is never sent).
     */
    public function actingAs(string $mode): self
    {
        if (! in_array($mode, ['none', 'optional', 'required'], true)) {
            throw new \InvalidArgumentException("`{$mode}` isn't none, optional or required.");
        }
        $copy = clone $this;
        $copy->actingAs = $mode;

        return $copy;
    }

    /**
     * The user the call runs as; the guard's current user when not given.
     */
    public function as(Authenticatable $user, ?string $guard = null): self
    {
        $copy = clone $this;
        $copy->user = $user;
        $copy->guard = $guard;

        return $copy;
    }

    public function needsTenant(bool $needs = true): self
    {
        $copy = clone $this;
        $copy->needsTenant = $needs;

        return $copy;
    }

    /**
     * The tenant the call runs in; stancl/tenancy's current tenant when not given.
     *
     * @param  array<string, mixed>  $data  what the host may know of it: scalars, never credentials
     */
    public function tenant(string $id, array $data = []): self
    {
        $copy = clone $this;
        $copy->tenant = $id;
        $copy->tenantData = $data;

        return $copy;
    }

    /**
     * Whether the package touches the app's database: `read` and `write` calls are refused inside
     * an open transaction.
     */
    public function db(string $db): self
    {
        if (! in_array($db, ['none', 'read', 'write'], true)) {
            throw new \InvalidArgumentException("`{$db}` isn't none, read or write.");
        }
        $copy = clone $this;
        $copy->db = $db;

        return $copy;
    }

    public function retryable(): bool
    {
        return $this->idempotent || $this->idempotencyKey !== null;
    }
}
