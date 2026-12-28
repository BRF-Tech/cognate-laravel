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
            $server = [];
            if (isset($case['type'])) {
                $server['CONTENT_TYPE'] = $case['type'];
            }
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
            }
        }
    }
}
