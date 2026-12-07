<?php

namespace Tests;

use Illuminate\Foundation\Testing\TestCase as BaseTestCase;
use Illuminate\Support\Str;
use Illuminate\Testing\TestResponse;
use Cognate\Bridge\Signer;

abstract class TestCase extends BaseTestCase
{
    /**
     * Run artisan commands (RefreshDatabase's migrate) without a mocked console: on Laravel 12
     * the mock needs Mockery, which this example doesn't install.
     *
     * @var bool
     */
    public $mockConsoleOutput = false;

    protected string $inbox;

    protected function setUp(): void
    {
        parent::setUp();

        $this->inbox = sys_get_temp_dir().'/cognate-example-inbox-'.Str::random(8);
        mkdir($this->inbox, 0777, true);
        config(['media-example.inbox' => $this->inbox, 'cognate-bridge.inbox' => $this->inbox]);
        config(['filesystems.disks.local.root' => sys_get_temp_dir().'/cognate-example-disk-'.Str::random(8)]);
    }

    /**
     * A signed bridge request, the way the Rust client sends it.
     *
     * @param  array<string, mixed>|string|null  $body
     * @param  array<string, string>  $headers  extra headers (or replacements for the signed ones)
     * @param  array<string, mixed>  $server  server variables, such as REMOTE_ADDR
     */
    protected function bridge(string $method, string $endpoint, array|string|null $body = null, array $headers = [], array $server = [], ?string $key = null, ?int $timestamp = null, ?string $signedEndpoint = null): TestResponse
    {
        $content = is_array($body) ? json_encode($body, JSON_THROW_ON_ERROR) : (string) $body;
        $timestamp = (string) ($timestamp ?? time());
        $nonce = bin2hex(random_bytes(16));
        $signingKey = Signer::deriveKey($key ?? (string) config('app.key'));
        $signature = Signer::sign($signingKey, Signer::requestPayload($method, $signedEndpoint ?? $endpoint, $timestamp, $nonce, $content));

        $headers = $headers + [
            'X-Cognate-Bridge-Timestamp' => $timestamp,
            'X-Cognate-Bridge-Nonce' => $nonce,
            'X-Cognate-Bridge-Signature' => $signature,
        ];

        return $this->unsigned($method, $endpoint, $content, $headers, $server);
    }

    /**
     * @param  array<string, string>  $headers
     * @param  array<string, mixed>  $server
     */
    protected function unsigned(string $method, string $endpoint, string $content = '', array $headers = [], array $server = []): TestResponse
    {
        $serverVars = $server + ['REMOTE_ADDR' => '127.0.0.1', 'CONTENT_TYPE' => 'application/json', 'HTTP_ACCEPT' => 'application/json'];
        foreach ($headers as $name => $value) {
            $serverVars['HTTP_'.strtoupper(str_replace('-', '_', $name))] = $value;
        }

        return $this->call($method, '/_cognate-bridge/'.$endpoint, [], [], [], $serverVars, $content);
    }

    /**
     * A signed forwarded request (http_forward), the way the Rust app sends it: to
     * /_cognate-bridge/forward{target}, with the envelope in X-Cognate-Bridge-Forward. `$sign` can change what is
     * signed, to test tampering: it gets and returns [method, target, envelope header].
     *
     * @param  array<string, mixed>  $envelope  overrides of the default envelope
     * @param  array<string, string>  $headers
     * @param  array<string, mixed>  $server
     * @param  array<string, mixed>  $parameters
     * @param  array<string, string>  $cookies
     * @param  array<string, mixed>  $files
     */
    protected function forward(string $method, string $target, array $envelope = [], array $headers = [], string $content = '', array $server = [], array $parameters = [], array $cookies = [], array $files = [], ?\Closure $sign = null, ?string &$nonce = null): TestResponse
    {
        $envelope += ['context' => new \stdClass, 'for' => '203.0.113.9', 'host' => 'app.example.com', 'length' => $content === '' ? null : strlen($content), 'proto' => 'https'];
        $header = rtrim(strtr(base64_encode(json_encode($envelope, JSON_THROW_ON_ERROR)), '+/', '-_'), '=');
        $timestamp = (string) time();
        $nonce = bin2hex(random_bytes(16));
        [$signedMethod, $signedTarget, $signedHeader] = $sign === null ? [$method, $target, $header] : $sign([$method, $target, $header]);
        $signature = Signer::sign(Signer::deriveKey((string) config('app.key')), Signer::forwardPayload($signedMethod, $signedTarget, $timestamp, $nonce, $signedHeader));

        $headers = $headers + [
            'X-Cognate-Bridge-Forward' => $header,
            'X-Cognate-Bridge-Timestamp' => $timestamp,
            'X-Cognate-Bridge-Nonce' => $nonce,
            'X-Cognate-Bridge-Signature' => $signature,
        ];
        $serverVars = $server + ['REMOTE_ADDR' => '127.0.0.1'];
        if ($content !== '') {
            $serverVars['CONTENT_LENGTH'] = (string) strlen($content);
        }
        foreach ($headers as $name => $value) {
            $serverVars['HTTP_'.strtoupper(str_replace('-', '_', $name))] = $value;
        }

        return $this->call($method, '/_cognate-bridge/forward'.$target, $parameters, $cookies, $files, $serverVars, $content);
    }

    /**
     * Whether the response carries a valid bridge signature for the nonce it answered.
     */
    protected function assertSignedResponse(TestResponse $response, string $nonce): void
    {
        $signature = $response->headers->get('X-Cognate-Bridge-Signature');
        $this->assertNotNull($signature, 'the response is not signed');
        $expected = Signer::sign(
            Signer::deriveKey((string) config('app.key')),
            Signer::responsePayload($nonce, $response->getStatusCode(), (string) $response->getContent()),
        );
        $this->assertSame($expected, $signature);
    }
}
