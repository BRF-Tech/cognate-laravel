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
            if (isset($case['only'])) {
                continue;
            }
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

    public function test_the_shared_grants_and_part_header_limit(): void
    {
        $vectors = json_decode(file_get_contents(__DIR__.'/../../../../../tools/vectors/php-request-guard.json'), true, flags: JSON_THROW_ON_ERROR);
        $forward = [
            'missing' => [],
            'upload' => ['uploads' => ['POST /panel/upload', 'POST app.example.com/panel/domain', 'POST /livewire-12345678/upload-file']],
            'raw' => ['raw' => ['POST /panel/hook']],
            'extra' => ['policy' => ['headers' => ['X-App-Region', 'X-Hook-Signature']]],
            'disabled' => ['guard' => false],
            'depth-one' => ['json_depth' => 1],
            'one-byte' => ['form_max_body' => 1],
        ];
        foreach ($vectors['limits'] as $case) {
            if ($case['kind'] === 'partHeader') {
                [$head, $tail] = ['Content-Disposition: form-data; name="', "\"\r\n"];
                $name = str_repeat('a', $case['bytes'] - strlen($head.$tail));
                $vectors['policies'][] = $case + ['policy' => 'missing', 'method' => 'POST', 'target' => '/panel/echo', 'type' => 'multipart/form-data; boundary=Box',
                    'body' => "--Box\r\n{$head}{$name}{$tail}\r\nx\r\n--Box--\r\n"];
            }
        }
        foreach ($vectors['policies'] as $case) {
            config(['cognate-bridge.forward' => $forward[$case['policy']]]);
            $guard = new \Cognate\Bridge\Http\ForwardGuard(app('config'));
            $body = self::body($case);
            $request = Request::create($case['target'], $case['method'], [], [], [], ['CONTENT_TYPE' => $case['type'] ?? ''], $body);
            $this->assertSame($case['expect'], $guard->check($request, $case['target'], $case['host'] ?? 'app.example.com', strlen($body), null, 'https')[0] ?? 0, $case['id']);
        }
    }

    /**
     * PHP's own server, whose parser has read a POST's multipart body before any of this code runs: a
     * body that Request::create() holds never shows that.
     */
    public function test_a_form_php_has_already_read(): void
    {
        $vectors = json_decode(file_get_contents(__DIR__.'/../../../../../tools/vectors/php-request-guard.json'), true, flags: JSON_THROW_ON_ERROR);
        $probe = stream_socket_server('tcp://127.0.0.1:0');
        $address = stream_socket_get_name($probe, false);
        fclose($probe);
        $log = tempnam(sys_get_temp_dir(), 'guard');
        $server = proc_open(
            [PHP_BINARY, '-d', 'max_input_nesting_level=64', '-d', 'post_max_size=8M', '-d', 'upload_max_filesize=8M', '-S', $address, __DIR__.'/../Fixtures/forward-guard-server.php'],
            [['file', '/dev/null', 'r'], ['file', $log, 'a'], ['file', $log, 'a']],
            $pipes,
        );
        try {
            for ($i = 0; $i < 100 && ! ($up = @fsockopen('tcp://'.$address)); $i++) {
                usleep(50000);
            }
            $this->assertNotFalse($up, (string) file_get_contents($log));
            fclose($up);
            $asked = 0;
            foreach ([...$vectors['requests'], ...$vectors['policies']] as $case) {
                // What the senders refuse as malformed never gets here, and PHP has read it its own way.
                if ($case['method'] !== 'POST' || ! str_starts_with($case['type'] ?? '', 'multipart/') || ! in_array($case['expect'], [0, 415], true)) {
                    continue;
                }
                $body = self::body($case);
                $answer = file_get_contents('http://'.$address.$case['target'], false, stream_context_create(['http' => [
                    'method' => 'POST', 'content' => $body, 'ignore_errors' => true,
                    'header' => ['Content-Type: '.$case['type'], 'X-Test-Missing: '.(($case['policy'] ?? '') === 'missing' ? '1' : '0'), 'X-Test-Host: '.($case['host'] ?? 'app.example.com')],
                ]]));
                $got = json_decode((string) $answer, true);
                $this->assertIsArray($got, $case['id'].': '.$answer.file_get_contents($log));
                $this->assertSame(0, $got['left'], $case['id'].': PHP left the body to be read');
                // PHP drops the bytes of a file that has no name, and a file whose name is too deep. Only the
                // senders can see them: here the second is a large form, on a route that takes no files.
                $expect = ['unnamed-file-with-data' => 0, 'lost-file-on-another-route' => 413][$case['id']] ?? $case['expect'];
                $this->assertSame($expect, $got['status'], $case['id']);
                if ($case['id'] === 'named-files') {
                    $this->assertSame(['a.txt'], $got['names'], 'the last of one name');
                }
                $asked++;
            }
            $this->assertGreaterThan(15, $asked);
        } finally {
            proc_terminate($server);
            proc_close($server);
            unlink($log);
        }
    }

    public function test_a_large_upload_without_a_signature_is_refused(): void
    {
        config(['cognate-bridge.forward.uploads' => ['POST /panel/upload']]);
        $ran = false;
        Route::post('/panel/upload', function () use (&$ran) {
            $ran = true;
        });
        $server = ['CONTENT_TYPE' => 'multipart/form-data; boundary=Box', 'CONTENT_LENGTH' => '3145728', 'REMOTE_ADDR' => '127.0.0.1'];
        // As PHP has it after reading the body: nothing is left of it, and no file.
        $this->assertSame(404, $this->call('POST', '/_cognate-bridge/forward/panel/upload', server: $server)->getStatusCode());
        $other = static fn (array $signed): array => [$signed[0], '/panel/other', $signed[2]];
        $this->assertSame(401, $this->forward('POST', '/panel/upload', ['length' => 3145728], server: $server, sign: $other)->getStatusCode());
        $this->assertFalse($ran);
    }

    /** @param  array<string, mixed>  $case */
    private static function body(array $case): string
    {
        if (isset($case['hex'])) {
            return hex2bin($case['hex']);
        }
        $tail = $case['tail'] ?? '';

        return $case['body'].str_repeat('a', max(0, ($case['size'] ?? 0) - strlen($case['body'].$tail))).$tail;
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
