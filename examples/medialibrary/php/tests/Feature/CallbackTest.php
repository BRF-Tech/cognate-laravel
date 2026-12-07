<?php

namespace Tests\Feature;

use App\Models\Post;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\DB;
use Cognate\Bridge\Callback\CallbackFailed;
use Cognate\Bridge\Callback\CallbackTransport;
use Cognate\Bridge\Callback\RustCallback;
use Tests\FakeRustApp;
use Tests\TestCase;

/**
 * Signed PHP -> Rust callbacks: what is sent and where, and re-entry (a synchronous callback
 * while the Rust app waits for this request) refused, while package events queue theirs.
 */
class CallbackTest extends TestCase
{
    use RefreshDatabase;

    private FakeRustApp $rust;

    protected function setUp(): void
    {
        parent::setUp();
        config(['queue.default' => 'database', 'cognate-bridge.callback.url' => 'http://127.0.0.1:8095']);
        $this->rust = new FakeRustApp((string) config('app.key'));
        $this->app->instance(CallbackTransport::class, $this->rust);
    }

    public function test_a_callback_is_signed_and_returns_the_rust_answer(): void
    {
        $result = RustCallback::send('invoice.paid', ['invoice' => 7], 'cb-1');

        $this->assertSame(['seen' => true], $result);
        [$request] = $this->rust->received;
        $this->assertTrue($request['signed']);
        $this->assertSame('http://127.0.0.1:8095/_cognate-bridge/callback/invoice.paid', $request['url']);
        $this->assertSame(['data' => ['invoice' => 7], 'id' => 'cb-1', 'name' => 'invoice.paid'], array_diff_key($request['body'], ['sent_at' => 1]));
        $this->assertSame('cb-1', $request['headers']['X-Cognate-Bridge-Callback-Id']);
    }

    public function test_where_a_callback_may_go(): void
    {
        foreach (['http://localhost:9000' => 'http://localhost:9000/_cognate-bridge/callback/a.b', 'https://rust.internal' => 'https://rust.internal/_cognate-bridge/callback/a.b', 'unix:///run/rust.sock' => 'http://localhost/_cognate-bridge/callback/a.b'] as $base => $url) {
            config(['cognate-bridge.callback.url' => $base]);
            RustCallback::send('a.b');
            $this->assertSame($url, end($this->rust->received)['url']);
        }
        $this->assertSame('/run/rust.sock', end($this->rust->received)['socket']);

        foreach (['http://10.0.0.5:8080', 'http://rust.internal', 'ftp://127.0.0.1', ''] as $base) {
            config(['cognate-bridge.callback.url' => $base]);
            try {
                RustCallback::send('a.b');
                $this->fail("{$base} was accepted");
            } catch (CallbackFailed $e) {
                $this->assertFalse($e->retryable);
            }
        }
        $this->expectException(\InvalidArgumentException::class);
        RustCallback::send('Not A Name');
    }

    public function test_an_answer_that_isnt_the_rust_app_s_fails(): void
    {
        $this->rust->signAnswers = false;
        try {
            RustCallback::send('a.b');
            $this->fail('an unsigned answer was accepted');
        } catch (CallbackFailed $e) {
            $this->assertFalse($e->retryable);
        }

        $this->rust->signAnswers = true;
        $this->rust->status = 503;
        try {
            RustCallback::send('a.b');
            $this->fail('a 503 was accepted');
        } catch (CallbackFailed $e) {
            $this->assertTrue($e->retryable);
        }
        $this->rust->status = 404;
        try {
            RustCallback::send('a.b');
        } catch (CallbackFailed $e) {
            $this->assertFalse($e->retryable);
        }
    }

    public function test_a_callback_from_inside_a_bridge_call_is_refused(): void
    {
        $this->bridge('POST', 'call', ['service' => 'files', 'method' => 'callBack', 'args' => new \stdClass])
            ->assertStatus(500)
            ->assertJsonPath('error.code', 'reentry_refused')
            ->assertJsonPath('error.exception', 'Cognate\\Bridge\\Callback\\ReentryRefused');

        $this->assertSame([], $this->rust->received, 'nothing reached the Rust app');
        // Outside the call, the same callback goes out.
        RustCallback::send('example.ping');
        $this->assertCount(1, $this->rust->received);
    }

    public function test_a_callback_from_inside_a_forwarded_request_is_refused(): void
    {
        config(['cognate-bridge.forward.prefixes' => ['/panel']]);

        $this->forward('GET', '/panel/callback-now')->assertStatus(409)->assertJsonPath('refused', true);
        $this->assertSame([], $this->rust->received);
    }

    public function test_a_package_event_inside_a_forwarded_request_queues_its_callback(): void
    {
        if (! function_exists('imagecreatetruecolor')) {
            $this->markTestSkipped('needs GD');
        }
        config(['cognate-bridge.forward.prefixes' => ['/panel']]);
        $post = Post::query()->create(['title' => 'With an image']);

        $response = $this->forward('GET', '/panel/posts/'.$post->id.'/image');

        $response->assertOk()->assertJsonPath('thumb', true);
        $this->assertSame([], $this->rust->received, 'not sent from inside the request');
        $this->assertSame(1, DB::table('jobs')->count());

        Artisan::call('queue:work', ['connection' => 'database', '--once' => true, '--sleep' => 0]);

        [$callback] = $this->rust->bodies('media.converted');
        $this->assertSame([
            'media' => ['type' => 'media', 'id' => $response->json('media')],
            'model' => ['type' => 'post', 'id' => $post->id],
            'collection' => 'images',
            'conversion' => 'thumb',
            'file_name' => 'generated.png',
        ], $callback['data']);
    }

    public function test_on_a_sync_queue_a_queued_callback_waits_for_the_response(): void
    {
        config(['queue.default' => 'sync']);
        $sent = [];
        $this->app->terminating(function () use (&$sent): void {
            $sent[] = count($this->rust->received);
        });

        RustCallback::queue('a.b', ['x' => 1]);
        $this->assertSame([], $this->rust->received);
        $this->app->terminate();

        $this->assertCount(1, $this->rust->received);
    }
}
