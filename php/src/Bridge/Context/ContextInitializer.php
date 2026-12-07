<?php

declare(strict_types=1);

namespace Cognate\Bridge\Context;

/**
 * A PHP context the Rust side can run calls and forwarded requests in, such as a tenant
 * (`tenant_context`). The bridge never knows what a context is: it asks the initializer to find
 * one, to enter it around a call, to leave it afterwards, and to describe it to Rust.
 *
 * Register one under a name in `cognate-bridge.contexts`:
 *
 *     'contexts' => [
 *         'tenant' => Cognate\Bridge\Context\StanclTenancy::class,
 *     ],
 *
 * Rust then resolves it (`bridge.resolve_context("tenant", "domain", host)`) and runs calls in it
 * (`bridge.in_context(&tenant)`). Every call that carries the context runs between enter() and
 * leave(), so nothing of one call's context leaks into the next one in a long-lived worker.
 */
interface ContextInitializer
{
    /**
     * The ID of the context that `$value` identifies by the key `$by` (such as `id` or
     * `domain`), or null when there is none.
     *
     * @throws \Cognate\Bridge\BridgeException 422 `context_key_unknown` for a key it doesn't know
     */
    public function resolve(string $by, string $value): ?string;

    /**
     * Enters the context with this ID.
     *
     * @throws ContextNotFound when there is no such context
     */
    public function enter(string $id): void;

    /**
     * Leaves the context entered last. Called once after every successful enter(), even when
     * the call failed.
     */
    public function leave(): void;

    /**
     * What Rust may know about the context, for its own queries: names (a schema, a database, a
     * connection), never a password, a username, a host or a URL. Values are scalars or null.
     *
     * @return array<string, scalar|null>
     *
     * @throws ContextNotFound when there is no such context
     */
    public function describe(string $id): array;
}
