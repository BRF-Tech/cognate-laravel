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
use Cognate\Bridge\Peer\PeerTransport;
use Cognate\Bridge\Peer\PeerUnavailable;
use Cognate\Bridge\Peer\Scope;
use Cognate\Bridge\Peer\TransactionOpen;
use Symfony\Component\HttpKernel\Exception\HttpException;
use Tests\FakeGoHost;
use Tests\TestCase;
use Throwable;

/**
 * PHP calls a Go package host (docs/bridge-peers.md) through PeerClient and the stub
 * `cargo cognate bridge generate --lang php` wrote (app/Cognate/Peers/Go/TextkitClient.php), against
 * a stand-in host: what is signed and sent, what is refused before sending, and how each answer
 * becomes PHP's own exception.
 */
class PeerClientTest extends TestCase
{
    // No RefreshDatabase: it runs every test inside a transaction, and a transaction is what
    // these tests open and close themselves.
    private FakeGoHost $go;

    protected function setUp(): void
    {
        parent::setUp();
        config(['cognate-bridge.peers.go' => ['url' => 'http://127.0.0.1:8097', 'audience' => 'laravel-go', 'retries' => 2]]);
        $this->go = new FakeGoHost((string) config('app.key'));
        $this->app->instance(PeerTransport::class, $this->go);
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

    public function test_a_call_is_signed_with_the_go_audience_key_and_carries_its_scope(): void
    {
        $this->go->reply(200, ['ok' => true, 'result' => 'HIHI'])->reply(200, ['ok' => true, 'result' => 'HI']);
        $before = Scope::nowMs();

        $this->assertSame('HIHI', $this->textkit()->shout('hi', 2));
        $this->assertSame('HI', $this->textkit()->shout('hi'));

        [$first, $second] = $this->go->received;
        $this->assertSame('http://127.0.0.1:8097/_cognate-bridge/call', $first['url']);
        $this->assertTrue($first['signed'], 'signed with the laravel-go key');
        $this->assertFalse($first['php_key'], 'never with the PHP bridge key');
        $this->assertSame(TextkitClient::SCHEMA_DIGEST, $first['headers']['X-Cognate-Bridge-Schema']);
        $this->assertSame(['service' => 'textkit', 'method' => 'shout', 'args' => ['text' => 'hi', 'times' => 2]], array_diff_key($first['body'], ['scope' => true]));
        $this->assertSame(['php'], $first['body']['scope']['chain']);
        // The budget (10 s) less the margin the host stops first by (250 ms).
        $this->assertGreaterThanOrEqual($before + 9_750, $first['body']['scope']['deadline']);
        $this->assertLessThan($before + 10_000, $first['body']['scope']['deadline']);
        $this->assertSame(['text' => 'hi'], $second['body']['args'], 'a null optional argument is left out');
        $this->assertNotSame($first['headers']['X-Cognate-Bridge-Nonce'], $second['headers']['X-Cognate-Bridge-Nonce']);
        $this->assertArrayNotHasKey('acting_as', $first['body']);
        $this->assertArrayNotHasKey('tenant', $first['body']);

        $this->go->reply(200, ['ok' => true, 'result' => 3]);
        $this->assertSame(3, $this->textkit()->tally('k'));
        $this->go->reply(200, ['ok' => true, 'result' => null]);
        $this->textkit()->explode();
        $this->assertStringContainsString('"args":{}', end($this->go->received)['raw'], 'no arguments travel as an object');
    }

    public function test_an_answer_the_host_did_not_sign_is_no_answer(): void
    {
        $this->go->reply(200, ['ok' => true, 'result' => 'X'], 'none')
            ->reply(200, ['ok' => true, 'result' => 'X'], 'other')
            ->reply(200, 'not json')
            ->reply(200, ['result' => 'X'])
            ->reply(404, ['ok' => false, 'error' => ['code' => 'not_found', 'message' => 'The bridge has no such endpoint.']], 'none')
            ->reply(500, 'the host fell over', 'none');

        foreach (range(1, 6) as $attempt) {
            $e = $this->thrown(fn () => $this->textkit()->tally('k'));
            $this->assertInstanceOf(PeerUnavailable::class, $e, "answer {$attempt}: ".$e->getMessage());
            $this->assertSame(502, $e->getStatusCode());
        }
    }

    public function test_error_answers_become_phps_own_exceptions(): void
    {
        $jammed = ['exception' => 'App\\Exceptions\\PrinterJammed', 'exception_chain' => ['App\\Exceptions\\PrinterJammed'], 'trace_id' => 't-1'];
        $this->go->fail(422, 'validation_failed', 'The kind is too long.', ['details' => ['errors' => ['kind' => ['The kind is too long.']]]])
            ->fail(410, 'http_error', 'This badge is gone.')
            ->fail(404, 'model_not_found', 'A model the call looked up does not exist.')
            ->fail(403, 'forbidden', 'The call refused the action.')
            ->fail(401, 'unauthenticated', 'The call needs a user.')
            ->fail(500, 'application_error', 'The printer is jammed.', $jammed)
            ->fail(500, 'application_error', 'withheld', ['exception' => 'Illuminate\\Validation\\ValidationException', 'exception_chain' => ['Illuminate\\Validation\\ValidationException']])
            ->fail(504, 'deadline_exceeded', 'late')
            ->fail(409, 'schema_mismatch', 'other schema')
            ->fail(422, 'invalid_arguments', 'args.kind: expected a string.')
            ->fail(508, 'peer_loop', 'loop');

        $e = $this->thrown(fn () => $this->textkit()->check('long'));
        $this->assertInstanceOf(ValidationException::class, $e);
        $this->assertSame(['kind' => ['The kind is too long.']], $e->errors());

        $e = $this->thrown(fn () => $this->textkit()->check('gone'));
        $this->assertInstanceOf(HttpException::class, $e);
        $this->assertSame([410, 'This badge is gone.'], [$e->getStatusCode(), $e->getMessage()]);

        $this->assertInstanceOf(ModelNotFoundException::class, $this->thrown(fn () => $this->textkit()->check('missing')));
        $this->assertInstanceOf(AuthorizationException::class, $this->thrown(fn () => $this->textkit()->check('denied')));
        $this->assertInstanceOf(AuthenticationException::class, $this->thrown(fn () => $this->textkit()->check('nouser')));

        $e = $this->thrown(fn () => $this->textkit()->check('jammed'));
        $this->assertInstanceOf(PeerCallFailed::class, $e);
        $this->assertSame(['The printer is jammed.', 'application_error', 't-1', 500], [$e->getMessage(), $e->errorCode, $e->traceId, $e->status]);
        $this->assertTrue($e->isA('\\App\\Exceptions\\PrinterJammed'));
        $this->assertFalse($e->isA('RuntimeException'));

        // A class the host names is never made: it travels as data.
        $e = $this->thrown(fn () => $this->textkit()->check('other'));
        $this->assertSame(PeerCallFailed::class, $e::class);
        $this->assertTrue($e->isA('Illuminate\\Validation\\ValidationException'));

        $this->assertInstanceOf(PeerUnavailable::class, $this->thrown(fn () => $this->textkit()->check('slow')));
        $this->assertInstanceOf(PeerUnavailable::class, $this->thrown(fn () => $this->textkit()->check('stale')));
        $e = $this->thrown(fn () => $this->textkit()->check('bad'));
        $this->assertInstanceOf(PeerCallFailed::class, $e);
        $this->assertSame('invalid_arguments', $e->errorCode);
        $e = $this->thrown(fn () => $this->textkit()->check('loop'));
        $this->assertInstanceOf(PeerLoop::class, $e);
        $this->assertSame(508, $e->getStatusCode());
    }

    public function test_only_calls_that_may_be_repeated_are_retried(): void
    {
        $this->go->unreachable()->fail(503, 'unavailable', 'busy')->reply(200, ['ok' => true, 'result' => 'A']);
        $this->assertSame('A', $this->textkit()->shout('a'));
        $this->assertCount(3, $this->go->received);
        $this->assertCount(3, array_unique(array_map(fn ($r) => $r['headers']['X-Cognate-Bridge-Nonce'], $this->go->received)));

        $this->go->received = [];
        $this->go->unreachable();
        $this->assertInstanceOf(PeerUnavailable::class, $this->thrown(fn () => $this->textkit()->tally('k')));
        $this->assertCount(1, $this->go->received, 'tally is not idempotent: never repeated');

        $this->go->received = [];
        $this->go->unreachable()->reply(200, ['ok' => true, 'result' => 1]);
        $keyed = $this->textkit()->with((new PeerOptions)->idempotencyKey('order-7'));
        $this->assertSame(1, $keyed->tally('k'));
        $this->assertCount(2, $this->go->received);
        $this->assertSame('order-7', $this->go->received[1]['headers']['Idempotency-Key']);
    }

    public function test_a_call_that_touches_the_database_is_refused_inside_a_transaction(): void
    {
        $this->go->reply(200, ['ok' => true, 'result' => 'A'])->reply(200, ['ok' => true, 'result' => 1]);

        DB::beginTransaction();
        try {
            $e = $this->thrown(fn () => $this->textkit()->record('note'));
            $this->assertInstanceOf(TransactionOpen::class, $e);
            $this->assertSame('textkit.record', $e->call);
            $this->assertSame([], $this->go->received, 'refused before sending');
            $this->assertSame('A', $this->textkit()->shout('a'), 'db: none runs inside a transaction');
        } finally {
            DB::rollBack();
        }

        $this->assertSame(1, $this->textkit()->record('note'));
        $this->assertCount(2, $this->go->received);
    }

    public function test_a_call_to_an_app_already_in_the_chain_is_refused_before_sending(): void
    {
        $e = $this->thrown(fn () => Scope::run(['chain' => ['rust', 'go', 'php'], 'deadline' => null], fn () => $this->textkit()->shout('a')));
        $this->assertInstanceOf(PeerLoop::class, $e);
        $this->assertSame(['go', ['rust', 'go', 'php']], [$e->target, $e->chain]);
        $this->assertSame([], $this->go->received);

        $this->go->reply(200, ['ok' => true, 'result' => 'A']);
        $deadline = Scope::nowMs() + 400;
        Scope::run(['chain' => ['rust', 'php'], 'deadline' => $deadline], fn () => $this->textkit()->shout('a'));
        [$sent] = $this->go->received;
        $this->assertSame(['rust', 'php'], $sent['body']['scope']['chain']);
        $this->assertSame($deadline, $sent['body']['scope']['deadline'], 'the smaller of its budget and what is left');
        $this->assertLessThanOrEqual(0.65, $sent['timeout'], 'what is left, plus the margin the host stops first by');
        $this->assertNull(Scope::current(), 'the scope ends with the call');
    }

    public function test_the_acting_user_and_the_tenant(): void
    {
        $user = (new User)->forceFill(['id' => 7, 'name' => 'Ada', 'email' => 'ada@example.com', 'password' => 'secret-password']);

        $this->assertInstanceOf(AuthenticationException::class, $this->thrown(fn () => $this->textkit()->greet()));
        $this->actingAs($user);
        $e = $this->thrown(fn () => $this->textkit()->greet());
        $this->assertInstanceOf(PeerCallFailed::class, $e);
        $this->assertStringContainsString("runs in the caller's tenant", $e->getMessage());
        $this->assertSame([], $this->go->received, 'both refused before sending');

        $this->go->reply(200, ['ok' => true, 'result' => 'hello'])->reply(200, ['ok' => true, 'result' => 'A']);
        $this->assertSame('hello', $this->textkit()->with((new PeerOptions)->tenant('acme', ['schema' => 'tenant_acme']))->greet());
        $this->textkit()->shout('a');
        [$greet, $shout] = $this->go->received;
        $this->assertSame(['guard' => 'web', 'id' => 7, 'attributes' => ['name' => 'Ada', 'email' => 'ada@example.com']], $greet['body']['acting_as']);
        $this->assertStringNotContainsString('secret-password', $greet['raw']);
        $this->assertStringNotContainsString('password', $greet['raw']);
        $this->assertSame(['id' => 'acme', 'data' => ['schema' => 'tenant_acme']], $greet['body']['tenant']);
        $this->assertArrayNotHasKey('acting_as', $shout['body'], 'a method that takes no user never gets one');
    }

    public function test_a_download_is_checked_against_its_signature(): void
    {
        $this->go->file("[hi] 12\n", 'badge.txt', 'text/plain')
            ->file("[hi] 13\n", 'badge.txt', 'text/plain', "[hi] 12\n")
            ->file("[hi] 12\n", 'badge.txt', 'text/plain', null, 99)
            ->fail(422, 'validation_failed', 'too long', ['details' => ['errors' => ['text' => ['The text is too long for a badge.']]]]);

        $download = $this->textkit()->badge('hi');
        $this->assertSame(["[hi] 12\n", 'badge.txt', 'text/plain'], [$download->contents(), $download->name, $download->contentType]);
        $this->assertInstanceOf(PeerUnavailable::class, $this->thrown(fn () => $this->textkit()->badge('hi')));
        $this->assertInstanceOf(PeerUnavailable::class, $this->thrown(fn () => $this->textkit()->badge('hi')));
        $this->assertInstanceOf(ValidationException::class, $this->thrown(fn () => $this->textkit()->badge(str_repeat('x', 30))));
    }

    public function test_where_a_call_may_go(): void
    {
        foreach (['http://10.0.0.5:8097' => 'only for loopback', 'ftp://127.0.0.1' => 'must be unix://', '' => 'is not set'] as $url => $message) {
            config(['cognate-bridge.peers.go.url' => $url]);
            $e = $this->thrown(fn () => $this->textkit()->tally('k'));
            $this->assertInstanceOf(PeerUnavailable::class, $e);
            $this->assertStringContainsString($message, $e->getMessage());
        }
        $this->assertSame([], $this->go->received);

        config(['cognate-bridge.peers.go.url' => 'unix:///run/app/go.sock']);
        $this->go->reply(200, ['ok' => true, 'result' => 1]);
        $this->textkit()->tally('k');
        $this->assertSame(['http://localhost/_cognate-bridge/call', '/run/app/go.sock'], [$this->go->received[0]['url'], $this->go->received[0]['socket']]);
    }
}
