<?php

namespace Tests\Feature;

use Database\Seeders\DatabaseSeeder;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Support\Str;
use Cognate\Bridge\Context\ContextResolver;
use App\Models\Tenant;
use Tests\TestCase;

/**
 * tenant_context: Rust resolves a tenant through the bridge, and calls that name it run inside
 * `tenancy()->initialize()` ... `end()` (Cognate\Bridge\Context\StanclTenancy).
 */
class ContextTest extends TestCase
{
    use RefreshDatabase;

    private string $id;

    private Tenant $tenant;

    protected function setUp(): void
    {
        parent::setUp();
        $this->id = 't'.Str::lower(Str::random(10));
        $this->tenant = DatabaseSeeder::tenant($this->id, $this->id.'.localhost');
    }

    protected function tearDown(): void
    {
        $this->tenant->database()->manager()->deleteDatabase($this->tenant);
        parent::tearDown();
    }

    private function resolve(string $by, string $value, string $context = 'tenant')
    {
        return $this->bridge('POST', 'context/resolve', ['context' => $context, 'by' => $by, 'value' => $value]);
    }

    /**
     * @param  array<string, mixed>  $args
     * @param  array<string, string>  $context
     */
    private function callIn(string $service, string $method, array $args = [], array $context = [], array $headers = [])
    {
        $body = ['service' => $service, 'method' => $method, 'args' => (object) $args];
        if ($context !== []) {
            $body['context'] = $context;
        }

        return $this->bridge('POST', 'call', $body, $headers);
    }

    public function test_tenants_resolve_by_id_and_domain_without_secrets(): void
    {
        $expected = [
            'name' => 'tenant',
            'id' => $this->id,
            'data' => ['driver' => 'sqlite', 'connection' => 'sqlite', 'database' => 'tenant_'.$this->id.'.sqlite', 'own_connection' => false],
        ];

        $this->resolve('id', $this->id)->assertOk()->assertExactJson(['ok' => true, 'result' => ['context' => $expected]]);
        $this->resolve('domain', $this->id.'.localhost')->assertOk()->assertJsonPath('result.context', $expected);
        $this->resolve('id', 'nobody')->assertOk()->assertJsonPath('result.context', null);
        $this->resolve('domain', 'nowhere.localhost')->assertOk()->assertJsonPath('result.context', null);
    }

    public function test_unknown_contexts_and_keys_are_refused(): void
    {
        $this->resolve('id', $this->id, 'shop')->assertStatus(404)->assertJsonPath('error.code', 'context_unknown');
        $this->resolve('api_key', 'secret')->assertStatus(422)->assertJsonPath('error.code', 'context_key_unknown');
        $this->resolve('Bad Key', 'x')->assertStatus(422)->assertJsonPath('error.code', 'invalid_context');
    }

    public function test_an_app_resolver_handles_its_own_keys(): void
    {
        config(['cognate-bridge.contexts.tenant' => [
            'initializer' => \Cognate\Bridge\Context\StanclTenancy::class,
            'resolvers' => ['api_key' => ApiKeyTenant::class],
        ]]);
        ApiKeyTenant::$tenants = ['key-1' => $this->id];

        $this->resolve('api_key', 'key-1')->assertOk()->assertJsonPath('result.context.id', $this->id);
        $this->resolve('api_key', 'key-2')->assertOk()->assertJsonPath('result.context', null);
    }

    public function test_calls_run_in_the_tenant_and_leave_it(): void
    {
        $context = ['tenant' => $this->id];

        $this->callIn('notes', 'tenant')->assertOk()->assertJsonPath('result', null);
        $this->callIn('notes', 'tenant', [], $context)->assertOk()->assertJsonPath('result', $this->id);
        $this->assertFalse(tenancy()->initialized);

        $this->callIn('notes', 'add', ['body' => 'first'], $context)->assertOk()->assertJsonPath('result', 1);
        $this->callIn('notes', 'all', [], $context)->assertOk()->assertJsonPath('result', ['first']);
        $this->assertFalse(tenancy()->initialized);

        // The notes table exists only in tenant databases.
        $this->callIn('notes', 'all')->assertStatus(500)->assertJsonPath('error.code', 'application_error');
    }

    public function test_bad_contexts_are_refused_before_the_method_runs(): void
    {
        $this->callIn('notes', 'tenant', [], ['tenant' => 'nobody'])->assertStatus(404)->assertJsonPath('error.code', 'context_not_found');
        $this->callIn('notes', 'tenant', [], ['shop' => 'x'])->assertStatus(404)->assertJsonPath('error.code', 'context_unknown');
        $this->bridge('POST', 'call', ['service' => 'notes', 'method' => 'tenant', 'args' => (object) [], 'context' => ['tenant']])
            ->assertStatus(422)->assertJsonPath('error.code', 'invalid_context');
        $this->callIn('notes', 'tenant', [], ['tenant' => 'a b'])->assertStatus(422)->assertJsonPath('error.code', 'invalid_context');
        $this->assertFalse(tenancy()->initialized);
    }

    public function test_idempotency_keys_are_scoped_to_the_context(): void
    {
        $other = 'u'.Str::lower(Str::random(10));
        $otherTenant = DatabaseSeeder::tenant($other, $other.'.localhost');
        try {
            $key = ['Idempotency-Key' => 'note-1'];
            $this->callIn('notes', 'add', ['body' => 'a'], ['tenant' => $this->id], $key)->assertOk();
            $this->callIn('notes', 'add', ['body' => 'a'], ['tenant' => $other], $key)->assertOk()->assertHeaderMissing('Idempotent-Replayed');
            $this->callIn('notes', 'add', ['body' => 'a'], ['tenant' => $this->id], $key)->assertOk()->assertHeader('Idempotent-Replayed', 'true');

            $this->callIn('notes', 'all', [], ['tenant' => $this->id])->assertJsonPath('result', ['a']);
            $this->callIn('notes', 'all', [], ['tenant' => $other])->assertJsonPath('result', ['a']);
        } finally {
            $otherTenant->database()->manager()->deleteDatabase($otherTenant);
        }
    }
}

/**
 * An app's own resolver, as an app would write one for API keys.
 */
class ApiKeyTenant implements ContextResolver
{
    /** @var array<string, string> */
    public static array $tenants = [];

    public function resolve(string $value): ?string
    {
        foreach (self::$tenants as $key => $tenant) {
            if (hash_equals($key, $value)) {
                return $tenant;
            }
        }

        return null;
    }
}
