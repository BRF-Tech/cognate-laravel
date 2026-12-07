<?php

namespace Tests\Feature;

use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Http\UploadedFile;
use Illuminate\Testing\TestResponse;
use Cognate\Bridge\Signer;
use Tests\TestCase;

/**
 * Files across the bridge: uploads sent with a call (multipart; the signed JSON part names each
 * file with its size and SHA-256) and Download results (bytes, signed with their metadata).
 */
class FilesTest extends TestCase
{
    use RefreshDatabase;

    public function test_an_uploaded_file_reaches_the_method_as_an_uploaded_file(): void
    {
        $bytes = "id,name\n1,Ada\n";
        $response = $this->multipart(['file' => $this->reference('upload0', 'people.csv', 'text/csv', $bytes), 'label' => 'import'], ['upload0' => $bytes]);

        $response->assertOk()->assertJsonPath('result', [
            'name' => 'people.csv',
            'type' => 'text/csv',
            'size' => strlen($bytes),
            'sha256' => hash('sha256', $bytes),
            'label' => 'import',
        ]);
    }

    public function test_a_file_that_isnt_the_signed_one_is_refused(): void
    {
        $bytes = 'the signed bytes';
        $this->multipart(['file' => $this->reference('upload0', 'a.txt', 'text/plain', $bytes)], ['upload0' => 'other bytes!!!!!'])
            ->assertStatus(422)->assertJsonPath('error.code', 'invalid_arguments');
        $this->multipart(['file' => $this->reference('upload0', 'a.txt', 'text/plain', $bytes)], ['upload0' => $bytes.'x'])
            ->assertStatus(422)->assertJsonPath('error.code', 'invalid_arguments');
        $this->multipart(['file' => $this->reference('upload1', 'a.txt', 'text/plain', $bytes)], ['upload0' => $bytes])
            ->assertStatus(422)->assertJsonPath('error.code', 'invalid_arguments');
        $this->multipart(['file' => 'upload0'], ['upload0' => $bytes])
            ->assertStatus(422)->assertJsonPath('error.code', 'invalid_arguments');
    }

    public function test_the_signature_covers_the_call_part(): void
    {
        $bytes = 'x';
        $call = json_encode(['service' => 'files', 'method' => 'inspect', 'args' => ['file' => $this->reference('upload0', 'a.txt', 'text/plain', $bytes)]]);
        $response = $this->multipart(null, ['upload0' => $bytes], $call, json_encode(['service' => 'files', 'method' => 'inspect', 'args' => new \stdClass]));
        $response->assertStatus(401)->assertJsonPath('error.code', 'signature_invalid');

        // Only calls take files.
        $this->multipart(null, ['upload0' => $bytes], '{}', null, 'auth/user')->assertStatus(400);
    }

    public function test_a_download_answers_with_its_bytes_signed(): void
    {
        $nonce = null;
        $response = $this->signedCall(['service' => 'files', 'method' => 'export', 'args' => ['name' => 'notes ö.txt', 'lines' => ['one', 'two']]], $nonce);

        $response->assertOk();
        $this->assertSame('application/octet-stream', $response->headers->get('Content-Type'));
        $body = $this->content($response);
        $this->assertSame("one\ntwo\n", $body);
        $meta = (string) $response->headers->get('X-Cognate-Bridge-Download');
        $this->assertSame(['length' => 8, 'name' => 'notes ö.txt', 'type' => 'text/plain'], json_decode(base64_decode(strtr($meta, '-_', '+/')), true));
        $this->assertSame(
            Signer::sign(Signer::deriveKey((string) config('app.key')), Signer::downloadPayload($nonce, 200, $meta, hash('sha256', $body))),
            $response->headers->get('X-Cognate-Bridge-Signature'),
        );
    }

    public function test_a_streamed_response_becomes_a_download(): void
    {
        $nonce = null;
        $response = $this->signedCall(['service' => 'files', 'method' => 'report', 'args' => ['rows' => 3]], $nonce);

        $response->assertOk();
        $this->assertSame("n,square\n1,1\n2,4\n3,9\n", $this->content($response));
        $meta = json_decode(base64_decode(strtr((string) $response->headers->get('X-Cognate-Bridge-Download'), '-_', '+/')), true);
        $this->assertSame('squares.csv', $meta['name']);
        $this->assertStringStartsWith('text/csv', $meta['type']);
    }

    public function test_downloads_and_uploads_have_their_own_rules(): void
    {
        $this->bridge('POST', 'call', ['service' => 'files', 'method' => 'export', 'args' => ['name' => 'a.txt', 'lines' => []]], ['Idempotency-Key' => 'k1'])
            ->assertStatus(422)->assertJsonPath('error.code', 'idempotency_unsupported');

        $schema = $this->bridge('GET', 'schema')->json('result');
        $this->assertTrue($schema['services']['files']['methods']['export']['returns']['x-cognate-bridge-download']);
        $this->assertTrue($schema['services']['files']['methods']['inspect']['params']['properties']['file']['x-cognate-upload']);
    }

    /**
     * A multipart call: `$args` signed into the `call` part (or `$call` as it is), `$files` as
     * file parts. `$signedCall` replaces what is signed, to test tampering.
     *
     * @param  array<string, mixed>|null  $args
     * @param  array<string, string>  $files  part => bytes
     */
    private function multipart(?array $args, array $files, ?string $call = null, ?string $signedCall = null, string $endpoint = 'call'): TestResponse
    {
        $call ??= json_encode(['service' => 'files', 'method' => 'inspect', 'args' => $args]);
        $timestamp = (string) time();
        $nonce = bin2hex(random_bytes(16));
        $signature = Signer::sign(Signer::deriveKey((string) config('app.key')), Signer::requestPayload('POST', $endpoint, $timestamp, $nonce, $signedCall ?? $call));
        $uploads = [];
        foreach ($files as $part => $bytes) {
            $path = tempnam(sys_get_temp_dir(), 'cognate-upload-');
            file_put_contents($path, $bytes);
            $uploads[$part] = new UploadedFile($path, 'client-name.bin', 'application/octet-stream', UPLOAD_ERR_OK, true);
        }

        return $this->call('POST', '/_cognate-bridge/'.$endpoint, ['call' => $call], [], $uploads, [
            'REMOTE_ADDR' => '127.0.0.1',
            'CONTENT_TYPE' => 'multipart/form-data; boundary=cognate-test',
            'HTTP_ACCEPT' => 'application/json',
            'HTTP_X_COGNATE_BRIDGE_TIMESTAMP' => $timestamp,
            'HTTP_X_COGNATE_BRIDGE_NONCE' => $nonce,
            'HTTP_X_COGNATE_BRIDGE_SIGNATURE' => $signature,
        ]);
    }

    /**
     * @return array{upload: array{part: string, name: string, type: string, size: int, sha256: string}}
     */
    private function reference(string $part, string $name, string $type, string $bytes): array
    {
        return ['upload' => ['part' => $part, 'name' => $name, 'type' => $type, 'size' => strlen($bytes), 'sha256' => hash('sha256', $bytes)]];
    }

    /**
     * @param  array<string, mixed>  $body
     */
    private function signedCall(array $body, ?string &$nonce): TestResponse
    {
        $content = json_encode($body);
        $timestamp = (string) time();
        $nonce = bin2hex(random_bytes(16));
        $signature = Signer::sign(Signer::deriveKey((string) config('app.key')), Signer::requestPayload('POST', 'call', $timestamp, $nonce, $content));

        return $this->unsigned('POST', 'call', $content, ['X-Cognate-Bridge-Timestamp' => $timestamp, 'X-Cognate-Bridge-Nonce' => $nonce, 'X-Cognate-Bridge-Signature' => $signature]);
    }

    private function content(TestResponse $response): string
    {
        return $response->baseResponse instanceof \Symfony\Component\HttpFoundation\StreamedResponse
            ? $response->streamedContent()
            : (string) $response->getContent();
    }
}
