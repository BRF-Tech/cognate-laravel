<?php

namespace Tests\Feature;

use App\Models\User;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Queue;
use Illuminate\Testing\TestResponse;
use Cognate\Bridge\Callback\CallbackTransport;
use Cognate\Bridge\Queue\BridgeJob;
use Cognate\Bridge\Queue\JobEnvelope;
use Cognate\Bridge\Signer;
use Tests\FakeRustApp;
use Tests\TestCase;

/**
 * Queued calls: `POST queue/dispatch` pushes a signed BridgeJob on the app's own queue (the
 * database driver here); a worker runs it like a call, and the outcome reaches the Rust app as
 * the signed `cognate.job` callback.
 */
class QueueTest extends TestCase
{
    use RefreshDatabase;

    private FakeRustApp $rust;

    /** Idempotency keys outlive a test in the file cache: each run uses its own. */
    private string $run;

    protected function setUp(): void
    {
        parent::setUp();
        $this->run = bin2hex(random_bytes(4));
        config([
            'queue.default' => 'database',
            'queue.connections.database.retry_after' => 600,
            'cognate-bridge.callback.url' => 'http://127.0.0.1:8095',
        ]);
        $this->rust = new FakeRustApp((string) config('app.key'));
        $this->app->instance(CallbackTransport::class, $this->rust);
    }

    public function test_a_queued_call_runs_once_on_a_worker_and_reports_back(): void
    {
        $counter = 'queued-'.bin2hex(random_bytes(4));
        $dispatched = $this->dispatch('diagnostics', 'increment', ['name' => $counter], 'key-1')->assertOk()->json('result');

        $this->assertSame(1, DB::table('jobs')->count());
        $payload = json_decode((string) DB::table('jobs')->value('payload'), true);
        $this->assertSame(BridgeJob::class.'@call', $payload['job']);
        $this->assertSame('cognate:diagnostics.increment', $payload['displayName']);
        $this->assertSame(3, $payload['maxTries']);
        $this->assertSame('1,2,4', $payload['backoff']);
        $this->assertGreaterThan(time(), $dispatched['expires_at']);
        $this->assertSame([], $this->rust->received, 'nothing runs before a worker takes the job');

        $this->work();

        $this->assertSame(0, DB::table('jobs')->count());
        [$callback] = $this->rust->bodies('cognate.job');
        $this->assertTrue($this->rust->received[0]['signed']);
        $this->assertSame('job:'.$dispatched['job'].':completed', $callback['id']);
        $this->assertSame(['job' => $dispatched['job'], 'idempotency_key' => 'key-1-'.$this->run, 'service' => 'diagnostics', 'method' => 'increment', 'context' => [], 'status' => 'completed', 'result' => 1, 'attempts' => 1], $callback['data']);
    }

    public function test_a_second_dispatch_with_the_same_key_pushes_nothing(): void
    {
        $first = $this->dispatch('diagnostics', 'increment', ['name' => 'twice'], 'key-2')->assertOk();
        $again = $this->dispatch('diagnostics', 'increment', ['name' => 'twice'], 'key-2')->assertOk()->assertHeader('Idempotent-Replayed', 'true');

        $this->assertSame($first->json('result.job'), $again->json('result.job'));
        $this->assertSame(1, DB::table('jobs')->count());
        $this->dispatch('diagnostics', 'increment', ['name' => 'other'], 'key-2')->assertStatus(422)->assertJsonPath('error.code', 'idempotency_key_reused');
        $this->bridge('POST', 'queue/dispatch', ['service' => 'diagnostics', 'method' => 'increment', 'args' => ['name' => 'x']])
            ->assertStatus(400)->assertJsonPath('error.code', 'bad_request');
    }

    public function test_the_same_envelope_twice_runs_the_method_once(): void
    {
        $counter = 'dup-'.bin2hex(random_bytes(4));
        $this->dispatch('diagnostics', 'increment', ['name' => $counter], 'key-3')->assertOk();
        // Someone with access to the queue's storage pushes the same signed job again.
        $row = (array) DB::table('jobs')->first();
        unset($row['id']);
        DB::table('jobs')->insert($row);

        $this->work();
        $this->work();

        $results = array_column(array_column($this->rust->bodies('cognate.job'), 'data'), 'result');
        $this->assertSame([1, 1], $results, 'the second run reports the first outcome');
        $this->assertSame(2, $this->bridge('POST', 'call', ['service' => 'diagnostics', 'method' => 'increment', 'args' => ['name' => $counter]])->json('result'));
    }

    public function test_a_tampered_job_never_runs(): void
    {
        $counter = 'tampered-'.bin2hex(random_bytes(4));
        $this->dispatch('diagnostics', 'increment', ['name' => $counter], 'key-4')->assertOk();
        $row = DB::table('jobs')->first();
        $payload = json_decode($row->payload, true);
        $payload['data']['envelope'] = str_replace($counter, $counter.'-x', $payload['data']['envelope']);
        DB::table('jobs')->where('id', $row->id)->update(['payload' => json_encode($payload)]);

        $this->work();

        $this->assertSame(1, DB::table('failed_jobs')->count());
        $this->assertSame([], $this->rust->received, 'an untrusted envelope gets no callback');
        $this->assertSame(1, $this->bridge('POST', 'call', ['service' => 'diagnostics', 'method' => 'increment', 'args' => ['name' => $counter]])->json('result'));
    }

    public function test_an_expired_job_fails_without_running(): void
    {
        $keys = Signer::keys((string) config('app.key'));
        $data = JobEnvelope::seal([
            'acting_as' => null, 'args' => ['name' => 'expired'], 'backoff' => [1], 'callback' => true, 'context' => new \stdClass,
            'expires_at' => time() - 1, 'id' => 'job-expired-'.$this->run, 'idempotency_key' => 'key-5', 'issued_at' => time() - 100,
            'method' => 'increment', 'service' => 'diagnostics', 'timeout' => 10, 'tries' => 1,
        ], $keys[0]);
        Queue::connection('database')->push(BridgeJob::class.'@call', $data);

        $this->work();

        [$callback] = $this->rust->bodies('cognate.job');
        $this->assertSame('expired', $callback['data']['status']);
        $this->assertSame('job_expired', $callback['data']['error']['code']);
        $this->assertSame('job:job-expired-'.$this->run.':expired', $callback['id']);
    }

    public function test_a_failing_method_is_retried_then_reported(): void
    {
        $this->dispatch('diagnostics', 'fail', [], 'key-6', ['tries' => 2, 'backoff' => [0]])->assertOk();

        $this->work();
        $this->assertSame([], $this->rust->bodies('cognate.job'), 'released for another try');
        $this->work();

        [$callback] = $this->rust->bodies('cognate.job');
        $this->assertSame('failed', $callback['data']['status']);
        $this->assertSame('application_error', $callback['data']['error']['code']);
        $this->assertSame(2, $callback['data']['attempts']);
        $this->assertStringNotContainsString('.env', json_encode($callback));
        $this->assertSame(1, DB::table('failed_jobs')->count());
    }

    public function test_the_acting_user_is_loaded_again_and_never_becomes_a_guest(): void
    {
        $ada = User::query()->create(['name' => 'Ada', 'email' => 'ada@example.com', 'password' => 'secret-password']);
        $this->dispatch('account', 'whoami', [], 'key-7', [], ['id' => $ada->id])->assertOk();
        $this->work();
        $this->assertSame($ada->id, $this->rust->bodies('cognate.job')[0]['data']['result']);

        $this->dispatch('account', 'whoami', [], 'key-8', [], ['id' => $ada->id])->assertOk();
        $ada->delete();
        $this->work();

        $callback = $this->rust->bodies('cognate.job')[1];
        $this->assertSame('failed', $callback['data']['status']);
        $this->assertSame('acting_as_not_found', $callback['data']['error']['code']);
        $this->assertArrayNotHasKey('result', $callback['data']);
    }

    public function test_what_a_worker_would_refuse_is_refused_at_dispatch(): void
    {
        $this->dispatch('media', 'list', ['post' => ['type' => 'post', 'id' => 999]], 'key-9')->assertStatus(404)->assertJsonPath('error.code', 'model_not_found');
        $this->dispatch('account', 'whoami', [], 'key-10', [], ['id' => 999])->assertStatus(404)->assertJsonPath('error.code', 'acting_as_not_found');
        $this->dispatch('media', 'purge', [], 'key-11')->assertStatus(404)->assertJsonPath('error.code', 'not_exposed');
        $this->dispatch('files', 'export', ['name' => 'a', 'lines' => []], 'key-12')->assertStatus(422)->assertJsonPath('error.code', 'not_queueable');
        $this->dispatch('diagnostics', 'ping', ['message' => 'x'], 'key-13', ['queue' => 'other'])->assertStatus(422)->assertJsonPath('error.code', 'invalid_job');
        $this->dispatch('diagnostics', 'ping', ['message' => 'x'], 'key-14', ['shell' => 'x'])->assertStatus(422)->assertJsonPath('error.code', 'invalid_job');
        $this->assertSame(0, DB::table('jobs')->count());

        $this->dispatch('diagnostics', 'ping', ['message' => 'x'], 'key-15', ['queue' => 'bridge', 'tries' => 99, 'timeout' => 9999])->assertOk();
        $row = DB::table('jobs')->first();
        $this->assertSame('bridge', $row->queue);
        $payload = json_decode($row->payload, true);
        $this->assertSame([5, 300], [$payload['maxTries'], $payload['timeout']], 'capped by cognate-bridge.queue');
    }

    public function test_the_sync_connection_is_refused(): void
    {
        config(['queue.default' => 'sync']);

        $this->dispatch('diagnostics', 'ping', ['message' => 'x'], 'key-16')->assertStatus(500)->assertJsonPath('error.code', 'bridge_misconfigured');
    }

    public function test_a_callback_the_rust_app_misses_is_queued_and_sent_later(): void
    {
        $this->rust->status = 0;
        $this->dispatch('diagnostics', 'ping', ['message' => 'later'], 'key-17')->assertOk();
        $this->work();

        $this->assertSame(1, DB::table('jobs')->count(), 'the callback waits on the queue');
        $this->assertStringContainsString('SendRustCallback', (string) DB::table('jobs')->value('payload'));

        $this->rust->status = 200;
        $this->work();
        $bodies = $this->rust->bodies('cognate.job');
        $this->assertCount(2, $bodies);
        $this->assertSame($bodies[0]['id'], $bodies[1]['id'], 'the same callback ID each time');
        $this->assertSame('later', $bodies[1]['data']['result']);
    }

    /**
     * @param  array<string, mixed>  $args
     * @param  array<string, mixed>  $job
     * @param  array<string, mixed>|null  $actingAs
     */
    private function dispatch(string $service, string $method, array $args, string $key, array $job = [], ?array $actingAs = null): TestResponse
    {
        $body = ['service' => $service, 'method' => $method, 'args' => $args === [] ? new \stdClass : $args];
        if ($job !== []) {
            $body['job'] = $job;
        }
        if ($actingAs !== null) {
            $body['acting_as'] = $actingAs;
        }

        return $this->bridge('POST', 'queue/dispatch', $body, ['Idempotency-Key' => $key.'-'.$this->run]);
    }

    private function work(): void
    {
        Artisan::call('queue:work', ['connection' => 'database', '--once' => true, '--queue' => 'default,bridge', '--sleep' => 0]);
    }
}
