<?php

namespace Tests\Feature;

use Database\Seeders\DatabaseSeeder;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Http\Request;
use Illuminate\Http\UploadedFile;
use Illuminate\Support\Facades\Route;
use Illuminate\Support\Str;
use Cognate\Bridge\Http\ForwardedRequests;
use Cognate\Bridge\Signer;
use Cognate\Diff\ActAs;
use App\Models\Tenant;
use Tests\TestCase;

/**
 * http_forward: a request forwarded by the Rust app runs through the app's own routes and
 * middleware, as the browser sent it, and only when it is signed and under a forwarded prefix.
 */
class ForwardTest extends TestCase
{
    use RefreshDatabase;

    /** @var list<Tenant> */
    private array $tenants = [];

    protected function tearDown(): void
    {
        foreach ($this->tenants as $tenant) {
            $tenant->database()->manager()->deleteDatabase($tenant);
        }
        parent::tearDown();
    }

    public function test_a_signed_forward_reaches_the_route_as_the_browser_sent_it(): void
    {
        $response = $this->forward('GET', '/panel/whoami?q=hi', nonce: $nonce);

        $response->assertOk()->assertExactJson([
            'user' => null,
            'ip' => '203.0.113.9',
            'secure' => true,
            'host' => 'app.example.com',
            'url' => 'https://app.example.com/panel/whoami?q=hi',
            'query' => 'hi',
            'cognate_headers' => [],
        ]);
        $this->assertSame(
            Signer::sign(Signer::deriveKey((string) config('app.key')), Signer::forwardResponsePayload($nonce, 200)),
            $response->headers->get('X-Cognate-Bridge-Signature'),
        );
    }

    public function test_a_diff_replay_in_the_envelope_reaches_the_rebuilt_request_as_headers(): void
    {
        // The Rust app's replay shim signed these into the envelope (ForwardReplay); PHP puts
        // them back for its own shim (Cognate\Diff\ActAs, registered only in a replay copy).
        $this->forward('GET', '/panel/whoami', ['replay' => ['act_as' => 'web:7', 'now' => '2026-12-03T10:00:00+00:00', 'token' => 'replay-token']])
            ->assertOk()
            ->assertJsonPath('cognate_headers', ['x-cognate-replay-token', 'x-cognate-replay-act-as', 'x-cognate-replay-now']);

        // Sent as headers instead, they never reach the app: only the envelope carries them.
        $this->forward('GET', '/panel/whoami', [], ['X-Cognate-Replay-Act-As' => 'web:7', 'X-Cognate-Replay-Token' => 'replay-token'])
            ->assertOk()
            ->assertJsonPath('cognate_headers', []);

        $this->forward('GET', '/panel/whoami', ['replay' => ['act_as' => 'web:7']])->assertStatus(400);
    }

    public function test_http_answers_and_config_in_the_envelope_reach_only_a_replay_copy(): void
    {
        $fakes = base64_encode((string) json_encode([['method' => 'GET', 'url' => 'https://upstream.test/status', 'status' => 203, 'body' => ['text' => 'recorded']]]));
        $replay = ['act_as' => null, 'now' => null, 'token' => 'replay-token', 'http_fakes' => $fakes, 'config' => '{"app.locale":"tr"}'];

        // Replay off (not a replay copy: the shim isn't bound): the bridge drops both, so a
        // production app never installs fakes or changes its config from an envelope.
        $this->forward('GET', '/panel/whoami', ['replay' => $replay])
            ->assertOk()
            ->assertJsonPath('cognate_headers', ['x-cognate-replay-token']);

        // Bounded: text of at most MAX_REPLAY_TEXT bytes, nothing else.
        $this->forward('GET', '/panel/whoami', ['replay' => ['token' => 't', 'http_fakes' => str_repeat('A', ForwardedRequests::MAX_REPLAY_TEXT + 1)]])->assertStatus(400);
        $this->forward('GET', '/panel/whoami', ['replay' => ['token' => 't', 'http_fakes' => [['method' => 'GET']]]])->assertStatus(400);
        $this->forward('GET', '/panel/whoami', ['replay' => ['token' => 't', 'config' => ['app.locale' => 'tr']]])->assertStatus(400);
    }

    public function test_a_replay_copy_answers_a_forwarded_request_s_http_calls_from_the_envelope(): void
    {
        // What a replay copy registers (Cognate\Diff\DiffServiceProvider): the shim, which runs
        // after ForwardedRequests. The harness replays from loopback, so the envelope says so.
        $this->app->bind(ActAs::class, static fn (): ActAs => new ActAs('replay-token'));
        $this->app->make(\Illuminate\Contracts\Http\Kernel::class)->pushMiddleware(ActAs::class);

        $answer = static fn (string $url, int $status, string $body): string => base64_encode((string) json_encode([['method' => 'GET', 'url' => $url, 'status' => $status, 'body' => ['text' => $body]]]));
        $envelope = static fn (string $fakes): array => ['replay' => ['act_as' => null, 'now' => null, 'token' => 'replay-token', 'http_fakes' => $fakes], 'for' => '127.0.0.1'];

        $this->forward('GET', '/panel/upstream', $envelope($answer('https://upstream.test/status', 203, 'recorded')))
            ->assertOk()
            ->assertExactJson(['status' => 203, 'body' => 'recorded']);

        // A call the recording doesn't hold stays stray: refused, never sent to the network.
        $this->forward('GET', '/panel/upstream', $envelope($answer('https://elsewhere.test/', 200, 'other')))
            ->assertStatus(502)
            ->assertJsonPath('stray', 'Attempted request to [https://upstream.test/status] without a matching fake.');

        // The shim bounds the list as it does the direct header: nothing PHP would build.
        $this->forward('GET', '/panel/upstream', $envelope(base64_encode('[{"method":"GET","url":"https://upstream.test/status","handler":"App\\\\Evil"}]')))
            ->assertStatus(403);

        // Tampered: the answers are signed with the rest of the envelope.
        $signed = $envelope($answer('https://upstream.test/status', 203, 'recorded'));
        $signed += ['context' => new \stdClass, 'host' => 'app.example.com', 'length' => null, 'proto' => 'https'];
        $signedHeader = rtrim(strtr(base64_encode(json_encode($signed, JSON_THROW_ON_ERROR)), '+/', '-_'), '=');
        $this->forward('GET', '/panel/upstream', $envelope($answer('https://upstream.test/status', 200, 'forged')), sign: fn (array $s) => [$s[0], $s[1], $signedHeader])
            ->assertStatus(401)
            ->assertJsonPath('error.code', 'signature_invalid');
    }

    public function test_the_envelope_decides_scheme_host_and_port(): void
    {
        $this->forward('GET', '/panel/whoami', ['proto' => 'http', 'host' => 'localhost:8080', 'for' => '2001:db8::1'])
            ->assertOk()
            ->assertJsonPath('secure', false)
            ->assertJsonPath('host', 'localhost:8080')
            ->assertJsonPath('ip', '2001:db8::1')
            ->assertJsonPath('url', 'http://localhost:8080/panel/whoami');
    }

    public function test_unsigned_forwards_look_like_a_missing_route(): void
    {
        $response = $this->call('GET', '/_cognate-bridge/forward/panel/whoami', [], [], [], ['REMOTE_ADDR' => '127.0.0.1']);

        $response->assertStatus(404)->assertJsonPath('error.code', 'not_found');
        $this->assertNull($response->headers->get('X-Cognate-Bridge-Signature'));
    }

    public function test_paths_outside_the_forwarded_prefixes_are_refused(): void
    {
        $this->forward('GET', '/whoami')->assertStatus(404)->assertJsonPath('error.code', 'not_forwarded');
        $this->forward('GET', '/panelists')->assertStatus(404)->assertJsonPath('error.code', 'not_forwarded');
        $this->forward('GET', '/_cognate-bridge/health')->assertStatus(404)->assertJsonPath('error.code', 'not_forwarded');

        config(['cognate-bridge.forward.prefixes' => []]);
        $this->forward('GET', '/panel/whoami')->assertStatus(404);
    }

    public function test_an_exact_entry_forwards_one_path(): void
    {
        config(['cognate-bridge.forward.prefixes' => ['/panel/whoami$']]);

        $this->forward('GET', '/panel/whoami')->assertOk();
        $this->forward('GET', '/panel/whoami/more')->assertStatus(404)->assertJsonPath('error.code', 'not_forwarded');
        $this->forward('GET', '/panel')->assertStatus(404)->assertJsonPath('error.code', 'not_forwarded');
    }

    public function test_dot_segments_are_refused_plain_and_encoded(): void
    {
        $this->forward('GET', '/panel/../_cognate-bridge/health')->assertStatus(400);
        $this->forward('GET', '/panel/%2e%2e/whoami')->assertStatus(400);
        $this->forward('GET', '/panel/.%2E/whoami')->assertStatus(400);
    }

    public function test_the_envelope_and_the_target_are_signed(): void
    {
        $other = rtrim(strtr(base64_encode('{"context":{},"for":"10.0.0.1","host":"app.example.com","length":null,"proto":"https"}'), '+/', '-_'), '=');
        $this->forward('GET', '/panel/whoami', sign: fn (array $signed) => [$signed[0], $signed[1], $other])
            ->assertStatus(401)->assertJsonPath('error.code', 'signature_invalid');
        $this->forward('GET', '/panel/whoami', sign: fn (array $signed) => [$signed[0], '/panel/counter', $signed[2]])
            ->assertStatus(401)->assertJsonPath('error.code', 'signature_invalid');
        $this->forward('GET', '/panel/whoami', sign: fn (array $signed) => ['POST', $signed[1], $signed[2]])
            ->assertStatus(401)->assertJsonPath('error.code', 'signature_invalid');
    }

    public function test_a_method_override_is_routed_and_the_real_method_is_signed(): void
    {
        // A form that can only POST asks for PATCH with `_method` (or X-HTTP-Method-Override).
        // The client signs the method it sends, POST; Laravel's override still picks the route.
        Route::patch('/panel/override', fn (Request $request) => response()->json([
            'method' => $request->method(),
            'real' => $request->getRealMethod(),
            'field' => $request->input('field'),
        ]));

        $this->forward('POST', '/panel/override', parameters: ['_method' => 'PATCH', 'field' => 'kept'])
            ->assertOk()
            ->assertExactJson(['method' => 'PATCH', 'real' => 'POST', 'field' => 'kept']);
        $this->forward('POST', '/panel/override', headers: ['X-HTTP-Method-Override' => 'PATCH'], parameters: ['field' => 'kept'])
            ->assertOk()
            ->assertExactJson(['method' => 'PATCH', 'real' => 'POST', 'field' => 'kept']);

        // Signed as the overriding method, it isn't the request that was sent.
        $this->forward('POST', '/panel/override', parameters: ['_method' => 'PATCH'], sign: fn (array $signed) => ['PATCH', $signed[1], $signed[2]])
            ->assertStatus(401)->assertJsonPath('error.code', 'signature_invalid');
    }

    public function test_a_bad_envelope_is_refused(): void
    {
        $this->forward('GET', '/panel/whoami', ['for' => 'not an address'])->assertStatus(400);
        $this->forward('GET', '/panel/whoami', ['proto' => 'gopher'])->assertStatus(400);
        $this->forward('GET', '/panel/whoami', ['host' => 'evil.example/path'])->assertStatus(400);
        $this->forward('GET', '/panel/whoami', ['context' => ['tenant' => ['nested']]])->assertStatus(422);
    }

    public function test_a_replayed_forward_is_refused(): void
    {
        $headers = [
            'X-Cognate-Bridge-Forward' => rtrim(strtr(base64_encode('{"context":{},"for":"203.0.113.9","host":"app.example.com","length":null,"proto":"https"}'), '+/', '-_'), '='),
            'X-Cognate-Bridge-Timestamp' => (string) time(),
            'X-Cognate-Bridge-Nonce' => bin2hex(random_bytes(16)),
        ];
        $headers['X-Cognate-Bridge-Signature'] = Signer::sign(
            Signer::deriveKey((string) config('app.key')),
            Signer::forwardPayload('GET', '/panel/whoami', $headers['X-Cognate-Bridge-Timestamp'], $headers['X-Cognate-Bridge-Nonce'], $headers['X-Cognate-Bridge-Forward']),
        );
        $server = ['REMOTE_ADDR' => '127.0.0.1'];
        foreach ($headers as $name => $value) {
            $server['HTTP_'.strtoupper(str_replace('-', '_', $name))] = $value;
        }

        $this->call('GET', '/_cognate-bridge/forward/panel/whoami', [], [], [], $server)->assertOk();
        $this->call('GET', '/_cognate-bridge/forward/panel/whoami', [], [], [], $server)
            ->assertStatus(401)->assertJsonPath('error.code', 'nonce_reused');
    }

    public function test_client_claims_from_headers_are_refused(): void
    {
        $this->forward('GET', '/panel/whoami', [], ['X-Forwarded-For' => '198.51.100.1'])
            ->assertStatus(403)->assertJsonPath('error.code', 'transport_not_allowed');
        $this->forward('GET', '/panel/whoami', [], [], '', ['REMOTE_ADDR' => '198.51.100.1'])
            ->assertStatus(403);
    }

    public function test_the_body_must_match_the_envelope_and_the_limit(): void
    {
        $this->forward('POST', '/panel/upload', ['length' => 3], ['X-CSRF-TOKEN' => 'x'], 'abcd')->assertStatus(400);

        config(['cognate-bridge.forward.max_body' => 2]);
        $this->forward('POST', '/panel/upload', [], [], 'abcd')->assertStatus(413);
    }

    public function test_sessions_csrf_and_uploads_are_the_php_app_s(): void
    {
        $page = $this->forward('GET', '/panel/counter');
        $page->assertOk()->assertSee('wire:snapshot', false);
        preg_match('/name="csrf-token" content="([^"]+)"/', (string) $page->getContent(), $match);
        $cookies = [];
        foreach ($page->headers->getCookies() as $cookie) {
            $cookies[$cookie->getName()] = (string) $cookie->getValue();
        }
        $this->assertArrayHasKey('example_php_session', $cookies);

        // Laravel skips the CSRF check in unit tests; the e2e test checks the 419 on a real server.
        $file = UploadedFile::fake()->createWithContent('photo.txt', 'forwarded upload');
        $this->forward('POST', '/panel/upload', [], ['X-CSRF-TOKEN' => $match[1]], '', [], ['field' => 'kept'], $cookies, ['file' => $file])
            ->assertOk()
            ->assertExactJson([
                'name' => 'photo.txt',
                'size' => 16,
                'sha256' => hash('sha256', 'forwarded upload'),
                'field' => 'kept',
            ]);
    }

    public function test_redirects_cookies_and_not_modified_pass_through(): void
    {
        $redirect = $this->forward('GET', '/panel/go');
        $redirect->assertRedirect('https://app.example.com/panel/counter');
        $this->assertContains('example_seen', array_map(fn ($cookie) => $cookie->getName(), $redirect->headers->getCookies()));
        $this->assertNotNull($redirect->headers->get('X-Cognate-Bridge-Signature'));

        $this->forward('GET', '/panel/cached', [], ['If-None-Match' => '"v1"'])->assertStatus(304);
        $this->forward('GET', '/panel/private')->assertRedirect('https://app.example.com/login');
    }

    public function test_contexts_in_the_envelope_are_entered_and_left(): void
    {
        $id = 'fwd'.Str::lower(Str::random(8));
        $this->tenants[] = DatabaseSeeder::tenant($id, $id.'.localhost');

        $this->forward('GET', '/panel/tenant', ['context' => ['tenant' => $id]])
            ->assertOk()->assertExactJson(['tenant' => $id]);
        $this->assertFalse(tenancy()->initialized, 'the context is left after the response');

        $this->forward('GET', '/panel/tenant')->assertOk()->assertExactJson(['tenant' => null]);
        $this->forward('GET', '/panel/tenant', ['context' => ['tenant' => 'nobody']])
            ->assertStatus(404)->assertJsonPath('error.code', 'context_not_found');
    }
}
