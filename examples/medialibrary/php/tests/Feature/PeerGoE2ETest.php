<?php

namespace Tests\Feature;

use App\Models\User;
use App\Cognate\Peers\Go\TextkitClient;
use Illuminate\Auth\Access\AuthorizationException;
use Illuminate\Auth\AuthenticationException;
use Illuminate\Database\Eloquent\ModelNotFoundException;
use Illuminate\Support\Facades\DB;
use Illuminate\Validation\ValidationException;
use Cognate\Bridge\Peer\PeerCallFailed;
use Cognate\Bridge\Peer\PeerLoop;
use Cognate\Bridge\Peer\PeerOptions;
use Cognate\Bridge\Peer\PeerUnavailable;
use Cognate\Bridge\Peer\Scope;
use Cognate\Bridge\Peer\TransactionOpen;
use Cognate\Bridge\Signer;
use Cognate\Bridge\Transport\Curl;
use Symfony\Component\HttpKernel\Exception\HttpException;
use Tests\TestCase;
use Throwable;

/**
 * PHP -> Go end to end: this app calls the textkit Go package through the Go package host
 * (go/bridge/peertest/host) with the stub `cargo cognate bridge generate --lang php` wrote. The run
 * script starts the host and sets COGNATE_BRIDGE_E2E_GO_HOST_URL; without it every test is skipped.
 */
class PeerGoE2ETest extends TestCase
{
    private string $url;

    protected function setUp(): void
    {
        parent::setUp();
        $url = (string) getenv('COGNATE_BRIDGE_E2E_GO_HOST_URL');
        if ($url === '') {
            $this->markTestSkipped('COGNATE_BRIDGE_E2E_GO_HOST_URL isn\'t set: run the bridge\'s end-to-end script.');
        }
        $this->url = $url;
        config(['cognate-bridge.peers.go' => ['url' => $url, 'audience' => 'laravel-go', 'timeout' => 5]]);
    }

    private function textkit(): TextkitClient
    {
        return $this->app->make(TextkitClient::class);
    }

    private function thrown(callable $call): Throwable
    {
        try {
            $call();
        } catch (Throwable $e) {
            return $e;
        }
        $this->fail('nothing was thrown');
    }

    /**
     * A raw signed call to the host, to look at the wire.
     *
     * @return array{status: int, headers: array<string, string>, body: array<string, mixed>}
     */
    private function raw(array $call, string $key, ?string $nonce = null): array
    {
        $body = json_encode($call, JSON_THROW_ON_ERROR);
        $timestamp = (string) time();
        $nonce ??= bin2hex(random_bytes(16));
        $answer = Curl::post($this->url.'/_cognate-bridge/call', null, [
            'Content-Type' => 'application/json',
            'X-Cognate-Bridge-Timestamp' => $timestamp,
            'X-Cognate-Bridge-Nonce' => $nonce,
            'X-Cognate-Bridge-Signature' => Signer::sign($key, Signer::requestPayload('POST', 'call', $timestamp, $nonce, $body)),
        ], $body, 5.0);

        return ['status' => $answer['status'], 'headers' => $answer['headers'], 'body' => (array) json_decode($answer['body'], true)];
    }

    public function test_php_calls_the_go_package(): void
    {
        $this->assertSame('HIHI', $this->textkit()->shout('hi', 2));
        $this->assertSame('HI', $this->textkit()->shout('hi'));
        $badge = $this->textkit()->badge('hi', 9);
        $this->assertSame(["[hi] 9\n", 'badge.txt', 'text/plain'], [$badge->contents(), $badge->name, $badge->contentType]);
        $this->assertSame('waited 20 ms', $this->textkit()->wait(20));
        $this->textkit()->check('ok');
    }

    public function test_every_error_kind_becomes_phps_own(): void
    {
        $e = $this->thrown(fn () => $this->textkit()->check('long'));
        $this->assertInstanceOf(ValidationException::class, $e);
        $this->assertSame(['kind' => ['The kind is too long.']], $e->errors());
        $e = $this->thrown(fn () => $this->textkit()->check('gone'));
        $this->assertInstanceOf(HttpException::class, $e);
        $this->assertSame([410, 'This badge is gone.'], [$e->getStatusCode(), $e->getMessage()]);
        $this->assertInstanceOf(AuthorizationException::class, $this->thrown(fn () => $this->textkit()->check('denied')));
        $this->assertInstanceOf(ModelNotFoundException::class, $this->thrown(fn () => $this->textkit()->check('missing')));
        $this->assertInstanceOf(AuthenticationException::class, $this->thrown(fn () => $this->textkit()->check('nouser')));
        $this->assertInstanceOf(ValidationException::class, $this->thrown(fn () => $this->textkit()->badge(str_repeat('x', 30))));

        $e = $this->thrown(fn () => $this->textkit()->check('jammed'));
        $this->assertInstanceOf(PeerCallFailed::class, $e);
        $this->assertSame('The printer is jammed.', $e->getMessage());
        $this->assertTrue($e->isA('App\\Exceptions\\PrinterJammed'));

        foreach ([fn () => $this->textkit()->check('other'), fn () => $this->textkit()->explode()] as $call) {
            $e = $this->thrown($call);
            $this->assertInstanceOf(PeerCallFailed::class, $e);
            $this->assertNotNull($e->traceId);
            $this->assertStringNotContainsString('/srv/', $e->getMessage());
            $this->assertStringNotContainsString('nil map', $e->getMessage());
        }

        // Over its 300 ms budget: the host answers deadline_exceeded, which is no usable answer.
        $e = $this->thrown(fn () => $this->textkit()->wait(2000));
        $this->assertInstanceOf(PeerUnavailable::class, $e);
        $this->assertStringContainsString('deadline_exceeded', $e->getMessage());
    }

    /**
     * The exception chains the Go host sends are the ones PHP's own classes have: the class, its
     * parents nearest first, its interfaces sorted.
     */
    public function test_the_hosts_exception_chains_are_phps(): void
    {
        $key = Signer::peerKey((string) config('app.key'), Signer::AUDIENCE_GO);
        foreach (['long' => 'validation_failed', 'gone' => 'http_error', 'missing' => 'model_not_found', 'denied' => 'forbidden', 'nouser' => 'unauthenticated'] as $kind => $code) {
            $answer = $this->raw(['service' => 'textkit', 'method' => 'check', 'args' => ['kind' => $kind]], $key);
            $this->assertSame($code, $answer['body']['error']['code']);
            $class = $answer['body']['error']['exception'];
            $this->assertTrue(class_exists($class), $class);
            $interfaces = array_values(class_implements($class));
            sort($interfaces, SORT_STRING);
            $this->assertSame(array_merge([$class], array_values(class_parents($class)), $interfaces), $answer['body']['error']['exception_chain'], $code);
        }
    }

    public function test_the_user_the_tenant_and_idempotency(): void
    {
        $this->assertInstanceOf(AuthenticationException::class, $this->thrown(fn () => $this->textkit()->greet()));
        $this->actingAs((new User)->forceFill(['id' => 7, 'name' => 'Ada', 'email' => 'ada@example.com', 'password' => 'x']));
        $this->assertSame('hello Ada (7) of acme', $this->textkit()->with((new PeerOptions)->tenant('acme'))->greet());

        $keyed = $this->textkit()->with((new PeerOptions)->idempotencyKey('php-e2e-tally'));
        $this->assertSame($keyed->tally('php-e2e'), $keyed->tally('php-e2e'));
        $e = $this->thrown(fn () => $keyed->tally('other-args'));
        $this->assertInstanceOf(PeerCallFailed::class, $e);
        $this->assertSame('idempotency_key_reused', $e->errorCode);
    }

    public function test_refusals_before_sending_and_at_the_host(): void
    {
        DB::beginTransaction();
        try {
            $this->assertInstanceOf(TransactionOpen::class, $this->thrown(fn () => $this->textkit()->record('note')));
            $this->assertSame('HI', $this->textkit()->shout('hi'), 'db: none inside a transaction');
        } finally {
            DB::rollBack();
        }
        $this->assertIsInt($this->textkit()->record('note'));

        $e = $this->thrown(fn () => Scope::run(['chain' => ['go', 'php'], 'deadline' => null], fn () => $this->textkit()->shout('a')));
        $this->assertInstanceOf(PeerLoop::class, $e);

        $appKey = (string) config('app.key');
        $go = Signer::peerKey($appKey, Signer::AUDIENCE_GO);
        $call = ['service' => 'textkit', 'method' => 'shout', 'args' => ['text' => 'a']];
        $nonce = bin2hex(random_bytes(16));
        $this->assertSame(200, $this->raw($call, $go, $nonce)['status']);
        $replayed = $this->raw($call, $go, $nonce);
        $this->assertSame([401, 'nonce_reused'], [$replayed['status'], $replayed['body']['error']['code']]);
        foreach ([Signer::peerKey($appKey, Signer::AUDIENCE_RUST), Signer::deriveKey($appKey)] as $other) {
            $refused = $this->raw($call, $other);
            $this->assertSame([401, 'signature_invalid'], [$refused['status'], $refused['body']['error']['code']]);
        }
        $loop = $this->raw($call + ['scope' => ['chain' => ['php', 'go']]], $go);
        $this->assertSame([508, 'peer_loop'], [$loop['status'], $loop['body']['error']['code']]);
        $late = $this->raw($call + ['scope' => ['deadline' => Scope::nowMs() - 1000]], $go);
        $this->assertSame([504, 'deadline_exceeded'], [$late['status'], $late['body']['error']['code']]);
    }
}
