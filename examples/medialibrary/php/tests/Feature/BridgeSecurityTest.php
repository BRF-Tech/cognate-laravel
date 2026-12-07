<?php

namespace Tests\Feature;

use App\Models\Post;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Cognate\Bridge\Signer;
use PHPUnit\Framework\Attributes\DataProvider;
use Tests\TestCase;

/**
 * The bridge endpoint is remote code execution if it accepts the wrong request. Each check of
 * VerifyBridgeRequest and of the allow list has a test here.
 */
class BridgeSecurityTest extends TestCase
{
    use RefreshDatabase;

    public static function endpoints(): array
    {
        return [
            'health' => ['GET', 'health'],
            'schema' => ['GET', 'schema'],
            'call' => ['POST', 'call'],
            'auth/user' => ['POST', 'auth/user'],
            'session/touch' => ['POST', 'session/touch'],
        ];
    }

    #[DataProvider('endpoints')]
    public function test_unsigned_requests_look_like_a_missing_route(string $method, string $endpoint): void
    {
        $response = $this->unsigned($method, $endpoint, $method === 'POST' ? '{}' : '');

        $response->assertStatus(404)->assertJsonPath('ok', false)->assertJsonPath('error.code', 'not_found');
        $this->assertNull($response->headers->get('X-Cognate-Bridge-Signature'), 'a rejected request must not get a signed response');

        // Even from outside loopback or through a proxy: nothing tells the bridge is there.
        $this->unsigned($method, $endpoint, '', [], ['REMOTE_ADDR' => '203.0.113.9'])->assertStatus(404);
        $this->unsigned($method, $endpoint, '', ['X-Forwarded-For' => '127.0.0.1'])->assertStatus(404);
    }

    public function test_a_partly_signed_request_gets_401(): void
    {
        $this->unsigned('GET', 'health', '', ['X-Cognate-Bridge-Nonce' => str_repeat('a', 32)])
            ->assertStatus(401)->assertJsonPath('error.code', 'signature_missing');
    }

    public function test_expired_signatures_get_401(): void
    {
        $this->bridge('GET', 'health', timestamp: time() - 120)
            ->assertStatus(401)->assertJsonPath('error.code', 'signature_expired');
    }

    public function test_signatures_from_the_future_get_401(): void
    {
        $this->bridge('GET', 'health', timestamp: time() + 120)
            ->assertStatus(401)->assertJsonPath('error.code', 'signature_expired');
    }

    public function test_signatures_under_another_key_get_401(): void
    {
        $this->bridge('GET', 'health', key: 'base64:'.base64_encode(random_bytes(32)))
            ->assertStatus(401)->assertJsonPath('error.code', 'signature_invalid');
    }

    public function test_a_body_changed_after_signing_gets_401(): void
    {
        $timestamp = (string) time();
        $nonce = bin2hex(random_bytes(16));
        $signed = json_encode(['service' => 'diagnostics', 'method' => 'ping', 'args' => ['message' => 'hi']]);
        $signature = Signer::sign(Signer::deriveKey((string) config('app.key')), Signer::requestPayload('POST', 'call', $timestamp, $nonce, $signed));

        $this->unsigned('POST', 'call', str_replace('hi', 'ho', $signed), [
            'X-Cognate-Bridge-Timestamp' => $timestamp,
            'X-Cognate-Bridge-Nonce' => $nonce,
            'X-Cognate-Bridge-Signature' => $signature,
        ])->assertStatus(401)->assertJsonPath('error.code', 'signature_invalid');
    }

    public function test_a_signature_for_one_endpoint_is_not_valid_for_another(): void
    {
        $this->bridge('GET', 'schema', signedEndpoint: 'health')
            ->assertStatus(401)->assertJsonPath('error.code', 'signature_invalid');
    }

    public function test_a_replayed_request_gets_401(): void
    {
        $timestamp = (string) time();
        $nonce = bin2hex(random_bytes(16));
        $headers = [
            'X-Cognate-Bridge-Timestamp' => $timestamp,
            'X-Cognate-Bridge-Nonce' => $nonce,
            'X-Cognate-Bridge-Signature' => Signer::sign(Signer::deriveKey((string) config('app.key')), Signer::requestPayload('GET', 'health', $timestamp, $nonce, '')),
        ];

        $this->unsigned('GET', 'health', '', $headers)->assertOk();
        $this->unsigned('GET', 'health', '', $headers)
            ->assertStatus(401)->assertJsonPath('error.code', 'nonce_reused');
    }

    public function test_previous_keys_still_verify(): void
    {
        $previous = 'base64:'.base64_encode(random_bytes(32));
        config(['app.previous_keys' => [$previous]]);

        $this->bridge('GET', 'health', key: $previous)->assertOk();
    }

    public static function remoteAddresses(): array
    {
        return [
            'private network' => ['10.1.2.3'],
            'public address' => ['203.0.113.7'],
            'IPv6' => ['2001:db8::1'],
        ];
    }

    #[DataProvider('remoteAddresses')]
    public function test_requests_from_outside_loopback_get_403_even_when_signed(string $address): void
    {
        $this->bridge('GET', 'health', server: ['REMOTE_ADDR' => $address])
            ->assertStatus(403)->assertJsonPath('error.code', 'transport_not_allowed');
    }

    public function test_loopback_and_unix_socket_peers_are_allowed(): void
    {
        $this->bridge('GET', 'health', server: ['REMOTE_ADDR' => '127.0.0.1'])->assertOk();
        $this->bridge('GET', 'health', server: ['REMOTE_ADDR' => '::1'])->assertOk();
        $this->bridge('GET', 'health', server: ['REMOTE_ADDR' => ''])->assertOk();
        $this->bridge('GET', 'health', server: ['REMOTE_ADDR' => '@'])->assertOk();
    }

    public function test_unix_socket_peers_are_refused_when_only_loopback_is_allowed(): void
    {
        config(['cognate-bridge.allow' => ['loopback']]);

        $this->bridge('GET', 'health', server: ['REMOTE_ADDR' => ''])->assertStatus(403);
    }

    public function test_a_private_network_can_be_allowed_by_cidr(): void
    {
        config(['cognate-bridge.allow' => ['loopback', '10.0.0.0/8']]);

        $this->bridge('GET', 'health', server: ['REMOTE_ADDR' => '10.1.2.3'])->assertOk();
        $this->bridge('GET', 'health', server: ['REMOTE_ADDR' => '192.168.1.2'])->assertStatus(403);
    }

    public static function forwardingHeaders(): array
    {
        return [
            'X-Forwarded-For' => ['X-Forwarded-For', '127.0.0.1'],
            'Forwarded' => ['Forwarded', 'for=127.0.0.1'],
            'X-Real-IP' => ['X-Real-IP', '127.0.0.1'],
        ];
    }

    #[DataProvider('forwardingHeaders')]
    public function test_proxied_requests_get_403_even_from_loopback(string $header, string $value): void
    {
        $this->bridge('GET', 'health', null, [$header => $value])
            ->assertStatus(403)->assertJsonPath('error.code', 'transport_not_allowed');
    }

    public function test_methods_without_expose_cannot_be_called(): void
    {
        $post = Post::query()->create(['title' => 'Keep my media']);

        $response = $this->bridge('POST', 'call', ['service' => 'media', 'method' => 'purge', 'args' => ['post' => ['type' => 'post', 'id' => $post->id]]]);

        $response->assertStatus(404)->assertJsonPath('error.code', 'not_exposed');
    }

    public static function unknownTargets(): array
    {
        return [
            'unknown service' => ['nope', 'ping'],
            'class name as service' => ['App\\Bridge\\MediaService', 'purge'],
            'framework class' => ['Illuminate\\Support\\Facades\\Artisan', 'call'],
            'magic method' => ['diagnostics', '__construct'],
            'php function' => ['diagnostics', 'system'],
        ];
    }

    #[DataProvider('unknownTargets')]
    public function test_names_outside_the_allow_list_are_not_found(string $service, string $method): void
    {
        $this->bridge('POST', 'call', ['service' => $service, 'method' => $method, 'args' => ['command' => 'id']])
            ->assertStatus(404)
            ->assertExactJson(['ok' => false, 'error' => ['code' => 'not_exposed', 'message' => 'No exposed method has this service and method name.']]);
    }

    public function test_application_errors_do_not_leak_messages_paths_or_traces(): void
    {
        config(['app.debug' => true]);

        $response = $this->bridge('POST', 'call', ['service' => 'diagnostics', 'method' => 'fail', 'args' => new \stdClass]);

        $response->assertStatus(500)
            ->assertJsonPath('error.code', 'application_error')
            ->assertJsonPath('error.exception', 'RuntimeException');
        $this->assertMatchesRegularExpression('/^[0-9a-f-]{36}$/', (string) $response->json('error.trace_id'));
        $this->assertNoLeak((string) $response->getContent());
    }

    public function test_unknown_endpoints_and_wrong_methods_do_not_leak(): void
    {
        config(['app.debug' => true]);

        $notFound = $this->unsigned('GET', 'nope');
        $notFound->assertStatus(404)->assertJsonPath('error.code', 'not_found');
        $this->assertNoLeak((string) $notFound->getContent());

        $wrongMethod = $this->unsigned('GET', 'call');
        $wrongMethod->assertStatus(405)->assertJsonPath('error.code', 'method_not_allowed');
        $this->assertNoLeak((string) $wrongMethod->getContent());
    }

    public function test_bad_json_does_not_leak(): void
    {
        config(['app.debug' => true]);

        $response = $this->bridge('POST', 'call', '{"service": ');

        $response->assertStatus(400)->assertJsonPath('error.code', 'bad_request');
        $this->assertNoLeak((string) $response->getContent());
    }

    public function test_bodies_over_the_limit_get_413(): void
    {
        config(['cognate-bridge.max_body' => 64]);

        $this->bridge('POST', 'call', ['service' => 'diagnostics', 'method' => 'ping', 'args' => ['message' => str_repeat('x', 100)]])
            ->assertStatus(413)->assertJsonPath('error.code', 'body_too_large');
    }

    public function test_the_bridge_refuses_a_volatile_nonce_store(): void
    {
        config(['cognate-bridge.cache_store' => 'array']);

        $this->bridge('GET', 'health')->assertStatus(500)->assertJsonPath('error.code', 'bridge_misconfigured');
    }

    public function test_verified_responses_are_signed_with_the_request_nonce(): void
    {
        $timestamp = (string) time();
        $nonce = bin2hex(random_bytes(16));
        $response = $this->unsigned('GET', 'health', '', [
            'X-Cognate-Bridge-Timestamp' => $timestamp,
            'X-Cognate-Bridge-Nonce' => $nonce,
            'X-Cognate-Bridge-Signature' => Signer::sign(Signer::deriveKey((string) config('app.key')), Signer::requestPayload('GET', 'health', $timestamp, $nonce, '')),
        ]);

        $response->assertOk();
        $this->assertSignedResponse($response, $nonce);
    }

    public function test_the_bridge_has_no_routes_when_disabled(): void
    {
        $saved = [$_ENV['COGNATE_BRIDGE_ENABLED'] ?? null, $_SERVER['COGNATE_BRIDGE_ENABLED'] ?? null, getenv('COGNATE_BRIDGE_ENABLED')];
        $_ENV['COGNATE_BRIDGE_ENABLED'] = $_SERVER['COGNATE_BRIDGE_ENABLED'] = 'false';
        putenv('COGNATE_BRIDGE_ENABLED=false');
        try {
            $this->refreshApplication();
            $this->assertFalse(app('router')->has('cognate.bridge.health'));
            $this->bridge('GET', 'health')->assertNotFound();
        } finally {
            $_ENV['COGNATE_BRIDGE_ENABLED'] = $saved[0];
            $_SERVER['COGNATE_BRIDGE_ENABLED'] = $saved[1];
            putenv('COGNATE_BRIDGE_ENABLED='.($saved[2] === false ? 'true' : $saved[2]));
        }
    }

    private function assertNoLeak(string $body): void
    {
        $this->assertStringNotContainsString(base_path(), $body);
        $this->assertStringNotContainsString('.env', $body);
        $this->assertStringNotContainsString('.php', $body);
        $this->assertStringNotContainsString('#0 ', $body);
        $this->assertStringNotContainsString('trace"', $body);
        $this->assertStringNotContainsString('Could not open', $body);
        $this->assertStringNotContainsString('vendor/', $body);
    }
}
