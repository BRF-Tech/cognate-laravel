<?php

namespace Tests\Feature;

use Cognate\Bridge\Signer;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Route;
use Tests\TestCase;

class ForwardGuardTest extends TestCase
{
    public function test_signed_requests_are_checked_again_before_application_dispatch(): void
    {
        $file = __DIR__.'/../../../../../tools/vectors/php-request-guard.json';
        $vectors = json_decode(file_get_contents($file), true, flags: JSON_THROW_ON_ERROR);
        $this->assertNotEmpty($vectors['requests']);
        config(['cognate-bridge.forward.raw' => ['POST /panel/hook']]);
        $seen = [];
        Route::any('/panel/echo', function (Request $request) use (&$seen) {
            $seen[] = $request->getContent();

            return response('', 204);
        });

        foreach ($vectors['requests'] as $case) {
            $id = $case['id'];
            $body = isset($case['hex']) ? hex2bin($case['hex']) : ($case['body'] ?? '');
            // Symfony otherwise supplies a form media type for untyped POSTs.
            $server = ['CONTENT_TYPE' => $case['type'] ?? ''];
            if (isset($case['encoding'])) {
                $server['HTTP_CONTENT_ENCODING'] = $case['encoding'];
            }
            $before = count($seen);
            $response = $this->forward($case['method'], $case['target'], content: $body, server: $server, nonce: $nonce);
            $status = $case['expect'] ?: 204;
            $this->assertSame($status, $response->getStatusCode(), $id);
            $this->assertSame(
                Signer::sign(Signer::deriveKey((string) config('app.key')), Signer::forwardResponsePayload($nonce, $status)),
                $response->headers->get('X-Cognate-Bridge-Signature'),
                $id,
            );
            $this->assertCount($before + ($case['expect'] === 0 ? 1 : 0), $seen, $id);
            if ($case['expect'] === 0) {
                $this->assertSame($body, $seen[$before], $id);
            } else {
                $this->assertSame('', $response->getContent(), $id);
            }
        }
    }

    public function test_prefix_policy_uses_the_matched_id_or_the_first_connector_pattern(): void
    {
        $path = tempnam(sys_get_temp_dir(), 'guard');
        $id = 'POST //{tenant}.example.com/panel/{x?}';
        try {
            file_put_contents($path, json_encode([
                'raw' => [$id],
                'routes' => [
                    ['id' => 'POST panel/reserved', 'methods' => ['POST'], 'regex' => '^/panel/reserved$'],
                    ['id' => $id, 'methods' => ['POST'], 'regex' => '^/panel(?:/[^/]+)?$', 'host_regex' => '^[^.]+[.]example[.]com$'],
                ],
            ], JSON_THROW_ON_ERROR));
            config(['cognate-bridge.forward.policy' => $path]);
            $guard = new \Cognate\Bridge\Http\ForwardGuard(app('config'));
            $guard->boot();
            $request = Request::create('/panel', 'POST', [], [], [], ['CONTENT_TYPE' => 'text/plain'], 'raw');
            $this->assertNull($guard->check($request, '/panel', 'shop.example.com:8080', 3, null, 'https'));
            $this->assertNull($guard->check($request, '/panel/ok', 'shop.example.com', 3, $id, 'https'));
            $this->assertSame(415, $guard->check($request, '/panel/reserved', 'shop.example.com', 3, null, 'https')[0]);
            $this->assertSame(415, $guard->check($request, '/panel', 'example.com', 3, null, 'https')[0]);
            $this->assertSame(415, $guard->check($request, '/panel', 'shop.example.com', 3, 'POST panel', 'https')[0]);
        } finally {
            unlink($path);
        }
    }

    public function test_the_configured_list_decides_and_a_missing_one_lets_bodies_through(): void
    {
        $check = function (array $forward, string $type, string $body): ?int {
            config(['cognate-bridge.forward' => $forward]);
            $guard = new \Cognate\Bridge\Http\ForwardGuard(app('config'));
            $guard->boot();
            $request = Request::create('/panel/7', 'POST', [], [], [], ['CONTENT_TYPE' => $type], $body);

            return $guard->check($request, '/panel/7', 'app.example.com', strlen($body), null, 'https')[0] ?? null;
        };
        $file = "--Box\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a\"\r\n\r\nx\r\n--Box--\r\n";
        $multipart = 'multipart/form-data; boundary=Box';
        // As the generated cognate-bridge.php has it. The form is a POST that names PUT in _method.
        $policy = ['uploads' => ['PUT panel/{id}'], 'routes' => [
            ['id' => 'PUT panel/{id}', 'methods' => ['PUT'], 'regex' => '^/panel/[^/]+$', 'host_regex' => null, 'scheme' => null, 'approx' => false],
        ]];
        $this->assertNull($check(['policy' => $policy], $multipart, $file));
        $this->assertSame(415, $check(['policy' => $policy], 'text/plain', 'a'));
        $this->assertSame(415, $check(['policy' => ['headers' => []]], $multipart, $file));

        // No list: what passed before the check keeps passing, and the other checks hold.
        $this->assertNull($check([], $multipart, $file));
        $this->assertNull($check([], 'text/plain', 'a'));
        $this->assertSame(400, $check([], 'application/json', '{'));

        $this->expectExceptionMessage('/nowhere/policy.json (COGNATE_BRIDGE_FORWARD_POLICY) cannot be read');
        $check(['policy' => '/nowhere/policy.json'], 'text/plain', 'a');
    }

    public function test_extra_headers_and_raw_permissions_are_explicit(): void
    {
        config(['cognate-bridge.forward.headers' => ['X-Region'], 'cognate-bridge.forward.raw' => ['POST /panel/hook']]);
        Route::post('/panel/hook', static fn (Request $request) => response()->json([
            $request->header('X-Region'), $request->header('X-Unlisted'),
            $request->server('HTTP_X_UNLISTED'), bin2hex($request->getContent()),
        ])->header('X-Powered-By', 'PHP'));
        $headers = ['X-Region' => 'west', 'X-Unlisted' => 'unlisted'];
        $server = ['CONTENT_TYPE' => 'application/octet-stream'];
        $response = $this->forward('POST', '/panel/hook', [], $headers, "\x00\xff", $server);
        $response->assertOk()->assertExactJson(['west', null, null, '00ff']);
        $response->assertHeaderMissing('X-Powered-By');
        $this->forward('POST', '/panel/hook-other', [], [], 'x', $server)->assertStatus(415);
        $this->forward('PUT', '/panel/hook', [], [], 'x', $server)->assertStatus(415);

        // The limit for forms and JSON doesn't hold for a route that reads the raw body.
        config(['cognate-bridge.forward.form_max_body' => 1]);
        $json = ['CONTENT_TYPE' => 'application/json'];
        $this->forward('POST', '/panel/hook', [], [], '{}', $json)->assertOk()->assertExactJson([null, null, null, '7b7d']);
        $this->forward('POST', '/panel/hook-other', [], [], '{}', $json)->assertStatus(413);
    }
}
