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
