<?php

namespace Tests\Feature;

use PHPUnit\Framework\TestCase;
use Cognate\Bridge\Signer;

/**
 * The shared vectors (php/tests/fixtures/bridge-vectors.json), read by crates/cognate/src/protocol.rs
 * too: PHP and Rust must sign alike. The key is a public test value (bytes 0x00..0x1f).
 */
class SignerVectorTest extends TestCase
{
    private const VECTORS = __DIR__.'/../../../../../php/tests/fixtures/bridge-vectors.json';

    /**
     * @return array<string, mixed>
     */
    private static function vectors(): array
    {
        if (! is_file(self::VECTORS)) {
            self::fail('The shared vectors are missing: '.self::VECTORS);
        }

        return json_decode((string) file_get_contents(self::VECTORS), true, 512, JSON_THROW_ON_ERROR);
    }

    private static function base64url(string $json): string
    {
        return rtrim(strtr(base64_encode($json), '+/', '-_'), '=');
    }

    public function test_the_key_derivation_matches_rust(): void
    {
        $v = self::vectors();

        $this->assertSame($v['derived_key'], bin2hex(Signer::deriveKey($v['app_key'])));
    }

    public function test_request_signatures_match_rust(): void
    {
        $v = self::vectors();
        $payload = Signer::requestPayload($v['request']['method'], $v['request']['endpoint'], $v['timestamp'], $v['nonce'], $v['request']['body']);

        $this->assertSame($v['request']['signature'], Signer::sign(Signer::deriveKey($v['app_key']), $payload));
    }

    public function test_forward_signatures_match_rust(): void
    {
        $v = self::vectors();
        $envelope = self::base64url($v['forward']['envelope_json']);
        $this->assertSame($v['forward']['envelope'], $envelope);

        $key = Signer::deriveKey($v['app_key']);
        $payload = Signer::forwardPayload($v['forward']['method'], $v['forward']['target'], $v['timestamp'], $v['nonce'], $envelope);
        $this->assertSame($v['forward']['signature'], Signer::sign($key, $payload));
        $this->assertSame($v['forward_response']['signature'], Signer::sign($key, Signer::forwardResponsePayload($v['nonce'], $v['forward_response']['status'])));
    }

    public function test_download_and_callback_signatures_match_rust(): void
    {
        $v = self::vectors();
        $key = Signer::deriveKey($v['app_key']);
        $meta = self::base64url($v['download']['meta_json']);
        $this->assertSame($v['download']['meta'], $meta);
        $this->assertSame($v['download']['signature'], Signer::sign($key, Signer::downloadPayload($v['nonce'], $v['download']['status'], $meta, hash('sha256', $v['download']['bytes']))));

        $this->assertSame($v['callback']['signature'], Signer::sign($key, Signer::callbackPayload($v['callback']['endpoint'], $v['timestamp'], $v['nonce'], $v['callback']['body'])));
        $this->assertSame($v['callback_response']['signature'], Signer::sign($key, Signer::callbackResponsePayload($v['nonce'], $v['callback_response']['status'], $v['callback_response']['body'])));
    }

    public function test_response_signatures_match_rust(): void
    {
        $v = self::vectors();
        $payload = Signer::responsePayload($v['nonce'], $v['response']['status'], $v['response']['body']);

        $this->assertSame($v['response']['signature'], Signer::sign(Signer::deriveKey($v['app_key']), $payload));
    }

    /**
     * The peer section: each audience's key, and the payloads above signed with it, as the Rust
     * and Go suites check them too.
     */
    public function test_peer_keys_and_signatures_match_the_shared_vectors(): void
    {
        $v = self::vectors();
        $peer = $v['peer'];
        $nonce = $v['nonce'];
        $timestamp = $v['timestamp'];

        $this->assertSame([Signer::AUDIENCE_GO, Signer::AUDIENCE_RUST], array_keys($peer['contexts']));
        foreach ($peer['contexts'] as $audience => $context) {
            $this->assertSame($context, Signer::peerContext($audience));
            $key = Signer::peerKey($v['app_key'], $audience);
            $this->assertSame($peer[$audience]['key'], bin2hex($key), $audience);
            $this->assertSame($key, Signer::deriveKey($v['app_key'], $context));
            $this->assertNotSame($v['derived_key'], bin2hex($key));

            $signed = [
                'request' => Signer::requestPayload($v['request']['method'], $v['request']['endpoint'], $timestamp, $nonce, $v['request']['body']),
                'response' => Signer::responsePayload($nonce, $v['response']['status'], $v['response']['body']),
                'forward' => Signer::forwardPayload($v['forward']['method'], $v['forward']['target'], $timestamp, $nonce, $v['forward']['envelope']),
                'forward_response' => Signer::forwardResponsePayload($nonce, $v['forward_response']['status']),
                'call' => Signer::requestPayload($peer['call']['method'], $peer['call']['endpoint'], $timestamp, $nonce, $peer['call']['body']),
                'download' => Signer::downloadPayload($nonce, $v['download']['status'], $v['download']['meta'], hash('sha256', $v['download']['bytes'])),
            ];
            foreach ($signed as $name => $payload) {
                $this->assertSame($peer[$audience][$name], Signer::sign($key, $payload), "{$audience} {$name}");
            }
        }
        $this->assertNotSame($peer[Signer::AUDIENCE_GO]['key'], $peer[Signer::AUDIENCE_RUST]['key']);

        $keys = Signer::keys($v['app_key'], [], Signer::peerContext(Signer::AUDIENCE_GO));
        $this->assertSame([Signer::peerKey($v['app_key'], Signer::AUDIENCE_GO)], $keys);
    }

    public function test_an_audience_is_a_plain_name(): void
    {
        $this->assertSame('cognate-bridge/v1/peer/laravel-zig', Signer::peerContext('laravel-zig'));
        foreach (['', 'Laravel-Go', 'laravel-go/x', 'laravel go', '-go', 'go-', 'a--b', str_repeat('a', 65)] as $audience) {
            try {
                Signer::peerContext($audience);
                $this->fail("`{$audience}` was accepted as an audience");
            } catch (\InvalidArgumentException) {
                $this->addToAssertionCount(1);
            }
        }
    }
}
