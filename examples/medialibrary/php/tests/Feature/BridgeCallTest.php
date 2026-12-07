<?php

namespace Tests\Feature;

use App\Models\Post;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Str;
use Cognate\Bridge\Schema\Canonical;
use Tests\TestCase;

class BridgeCallTest extends TestCase
{
    use RefreshDatabase;

    public function test_health_reports_the_protocol_and_the_schema_digest(): void
    {
        $health = $this->bridge('GET', 'health')->assertOk()->json('result');
        $schema = $this->bridge('GET', 'schema')->assertOk()->json('result');

        $this->assertSame('cognate.bridge/1', $health['protocol']);
        $this->assertSame($schema['digest'], $health['schema_digest']);
        $this->assertSame('example_php_session', $health['session_cookie']);
        $this->assertIsInt($health['max_execution_time']);
    }

    public function test_the_schema_describes_the_exposed_methods_only(): void
    {
        $schema = $this->bridge('GET', 'schema')->assertOk()->json('result');

        $this->assertSame(['account', 'diagnostics', 'files', 'media', 'medialibrary', 'notes'], array_keys($schema['services']));
        $this->assertSame(['add', 'list'], array_keys($schema['services']['media']['methods']));
        $this->assertSame(['post', 'path', 'collection'], $schema['services']['media']['methods']['add']['params']['x-cognate-order']);
        $this->assertSame(['post', 'path'], $schema['services']['media']['methods']['add']['params']['required']);
        $this->assertSame(['$ref' => '#/$defs/MediaDto'], $schema['services']['media']['methods']['add']['returns']);
        $this->assertSame('post', $schema['$defs']['PostRef']['x-cognate-model']);
        $this->assertSame(['type' => 'object', 'additionalProperties' => ['type' => 'boolean']], $schema['$defs']['MediaDto']['properties']['generatedConversions']);
        $this->assertSame([1, 2, 3], $schema['$defs']['Priority']['enum']);
        $this->assertSame(['Low', 'Normal', 'High'], $schema['$defs']['Priority']['x-cognate-cases']);

        // The digest covers the JSON as sent, so decode objects as objects: an empty `{}` (the
        // params of a method without parameters) must stay an object, as it does in Rust.
        $raw = json_decode((string) $this->bridge('GET', 'schema')->getContent(), false, 512, JSON_THROW_ON_ERROR)->result;
        $this->assertEquals(new \stdClass, $raw->services->diagnostics->methods->fail->params->properties);
        $this->assertSame(Canonical::digest($raw), $raw->digest);
    }

    public function test_media_add_attaches_a_file_from_the_inbox(): void
    {
        $post = Post::query()->create(['title' => 'With an attachment']);
        file_put_contents($this->inbox.'/notes.txt', "Hello from the Rust app\n");

        $response = $this->bridge('POST', 'call', [
            'service' => 'media',
            'method' => 'add',
            'args' => ['post' => ['type' => 'post', 'id' => $post->id], 'path' => 'notes.txt', 'collection' => 'attachments'],
        ]);

        $response->assertOk()
            ->assertJsonPath('ok', true)
            ->assertJsonPath('result.owner', ['type' => 'post', 'id' => $post->id])
            ->assertJsonPath('result.collection', 'attachments')
            ->assertJsonPath('result.fileName', 'notes.txt')
            ->assertJsonPath('result.mimeType', 'text/plain')
            ->assertJsonPath('result.size', 24);
        $this->assertTrue(Str::isUuid($response->json('result.uuid')));
        $this->assertMatchesRegularExpression('/^\d{4}-\d{2}-\d{2}T/', $response->json('result.createdAt'));

        $row = DB::table('media')->where('id', $response->json('result.id'))->first();
        $this->assertSame('post', $row->model_type);
        $this->assertFileDoesNotExist($this->inbox.'/notes.txt', 'medialibrary moves the file out of the inbox');
    }

    public function test_media_list_returns_the_media_of_a_post(): void
    {
        $post = Post::query()->create(['title' => 'Two files']);
        foreach (['a.txt', 'b.txt'] as $name) {
            file_put_contents($this->inbox.'/'.$name, $name);
            $this->bridge('POST', 'call', ['service' => 'media', 'method' => 'add', 'args' => ['post' => ['type' => 'post', 'id' => $post->id], 'path' => $name]])->assertOk();
        }

        $response = $this->bridge('POST', 'call', ['service' => 'media', 'method' => 'list', 'args' => ['post' => ['type' => 'post', 'id' => $post->id]]]);

        $response->assertOk();
        $this->assertSame(['a.txt', 'b.txt'], array_column($response->json('result'), 'fileName'));
    }

    public function test_paths_outside_the_inbox_are_refused_with_a_public_message(): void
    {
        $post = Post::query()->create(['title' => 'No secrets']);

        $response = $this->bridge('POST', 'call', ['service' => 'media', 'method' => 'add', 'args' => ['post' => ['type' => 'post', 'id' => $post->id], 'path' => '../../.env']]);

        $response->assertStatus(500)
            ->assertJsonPath('error.code', 'application_error')
            ->assertJsonPath('error.exception', 'App\\Bridge\\InboxException')
            ->assertJsonPath('error.message', 'The path must be a file name inside the shared inbox.');
    }

    public function test_arguments_are_checked_strictly(): void
    {
        $post = Post::query()->create(['title' => 'Strict']);
        $call = fn (array $args) => $this->bridge('POST', 'call', ['service' => 'media', 'method' => 'add', 'args' => $args]);

        $call(['post' => ['type' => 'post', 'id' => (string) $post->id], 'path' => 'x'])
            ->assertStatus(422)->assertJsonPath('error.code', 'invalid_arguments')->assertJsonPath('error.message', 'args.post.id: expected an integer.');
        $call(['post' => ['type' => 'user', 'id' => 1], 'path' => 'x'])
            ->assertStatus(422)->assertJsonPath('error.message', 'args.post: expected a `post` reference.');
        $call(['post' => ['type' => 'post', 'id' => $post->id]])
            ->assertStatus(422)->assertJsonPath('error.message', 'args.path: missing required argument.');
        $call(['post' => ['type' => 'post', 'id' => $post->id], 'path' => 'x', 'extra' => 1])
            ->assertStatus(422)->assertJsonPath('error.message', 'args: unknown argument `extra`.');
        $call(['post' => ['type' => 'post', 'id' => $post->id], 'path' => 42])
            ->assertStatus(422)->assertJsonPath('error.message', 'args.path: expected a string, got an integer.');
    }

    public function test_missing_models_are_404(): void
    {
        $this->bridge('POST', 'call', ['service' => 'media', 'method' => 'add', 'args' => ['post' => ['type' => 'post', 'id' => 999], 'path' => 'x']])
            ->assertStatus(404)->assertJsonPath('error.code', 'model_not_found');
    }

    public function test_a_caller_built_from_another_schema_is_refused(): void
    {
        $this->bridge('POST', 'call', ['service' => 'diagnostics', 'method' => 'ping', 'args' => ['message' => 'hi']], ['X-Cognate-Bridge-Schema' => 'sha256:'.str_repeat('0', 64)])
            ->assertStatus(409)->assertJsonPath('error.code', 'schema_mismatch');
    }

    public function test_values_round_trip_through_every_supported_type(): void
    {
        $sample = [
            'title' => 'Ünïcode / "quotes"',
            'visibility' => 'unlisted',
            'priority' => 3,
            'numbers' => [1, 2, 3],
            'labels' => ['en' => 'Hello', 'tr' => 'Merhaba'],
            'history' => [1, 2],
            'ratio' => 0.5,
            'pinned' => true,
            'publishedAt' => '2026-12-02T10:00:00.000+00:00',
            'note' => null,
        ];

        $this->bridge('POST', 'call', ['service' => 'diagnostics', 'method' => 'echo', 'args' => ['sample' => $sample]])
            ->assertOk()->assertExactJson(['ok' => true, 'result' => $sample]);

        $this->bridge('POST', 'call', ['service' => 'diagnostics', 'method' => 'echo', 'args' => ['sample' => ['visibility' => 'secret'] + $sample]])
            ->assertStatus(422)->assertJsonPath('error.message', 'args.sample.visibility: `secret` is not a valid Visibility.');
    }

    public function test_an_idempotency_key_replays_the_first_outcome(): void
    {
        $name = Str::random(10);
        $call = fn (string $key, string $counter) => $this->bridge('POST', 'call', ['service' => 'diagnostics', 'method' => 'increment', 'args' => ['name' => $counter]], ['Idempotency-Key' => $key]);

        $first = $call('key-'.$name, $name)->assertOk();
        $again = $call('key-'.$name, $name)->assertOk();
        $this->assertSame($first->json('result'), $again->json('result'));
        $this->assertSame('true', $again->headers->get('Idempotent-Replayed'));

        $call('key-'.$name, $name.'-other')->assertStatus(422)->assertJsonPath('error.code', 'idempotency_key_reused');

        $fresh = $call('other-'.$name, $name)->assertOk();
        $this->assertSame($first->json('result') + 1, $fresh->json('result'));
    }

    public function test_an_http_error_keeps_its_status_and_message(): void
    {
        $this->bridge('POST', 'call', ['service' => 'diagnostics', 'method' => 'refuse', 'args' => ['status' => 409]])
            ->assertStatus(409)
            ->assertJsonPath('error.code', 'http_error')
            ->assertJsonPath('error.message', 'Refused by the method.');
    }

    public function test_a_batch_runs_each_call_and_answers_each_outcome(): void
    {
        $response = $this->bridge('POST', 'batch', ['calls' => [
            ['service' => 'diagnostics', 'method' => 'ping', 'args' => ['message' => 'one']],
            ['service' => 'media', 'method' => 'purge', 'args' => new \stdClass],
            ['service' => 'diagnostics', 'method' => 'ping', 'args' => ['message' => 2]],
            ['service' => 'account', 'method' => 'renamePost', 'args' => ['post' => ['type' => 'post', 'id' => 1], 'title' => 'x']],
            ['service' => 'diagnostics', 'method' => 'refuse', 'args' => ['status' => 409]],
            ['service' => 'diagnostics', 'method' => 'ping', 'args' => ['message' => 'three']],
        ]]);

        $response->assertOk();
        $outcomes = $response->json('result');
        $this->assertSame(['status' => 200, 'ok' => true, 'result' => 'one'], $outcomes[0]);
        $this->assertSame([404, 'not_exposed'], [$outcomes[1]['status'], $outcomes[1]['error']['code']]);
        $this->assertSame([422, 'invalid_arguments'], [$outcomes[2]['status'], $outcomes[2]['error']['code']]);
        $this->assertSame([401, 'unauthenticated'], [$outcomes[3]['status'], $outcomes[3]['error']['code']]);
        $this->assertSame([409, 'http_error'], [$outcomes[4]['status'], $outcomes[4]['error']['code']]);
        $this->assertSame('three', $outcomes[5]['result'], 'a failed call does not stop the others');
    }

    public function test_a_batch_has_limits(): void
    {
        $this->bridge('POST', 'batch', ['calls' => []])->assertStatus(400);
        config(['cognate-bridge.max_batch' => 2]);
        $ping = ['service' => 'diagnostics', 'method' => 'ping', 'args' => ['message' => 'x']];
        $this->bridge('POST', 'batch', ['calls' => [$ping, $ping, $ping]])->assertStatus(400);
        $this->bridge('POST', 'batch', ['calls' => [$ping]], ['Idempotency-Key' => 'k'])->assertStatus(422)->assertJsonPath('error.code', 'idempotency_unsupported');
        $this->bridge('POST', 'batch', ['calls' => [['service' => 'files', 'method' => 'export', 'args' => ['name' => 'a', 'lines' => []]]]])
            ->assertOk()->assertJsonPath('result.0.error.code', 'not_batchable');
    }
}
