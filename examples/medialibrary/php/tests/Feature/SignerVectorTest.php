<?php

namespace Tests\Feature;

use PHPUnit\Framework\TestCase;
use Phrust\Bridge\Signer;

/**
 * The shared vectors (php/tests/fixtures/bridge-vectors.json), read by crates/phrust/src/protocol.rs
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
}
