<?php

namespace Tests\Feature;

use App\Models\Post;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Tests\TestCase;

/**
 * adapter_call: the adapter generated from ../cognate/bridge-adapters.json
 * (app/Cognate/Adapters) makes exactly the medialibrary calls the manifest describes.
 */
class AdapterTest extends TestCase
{
    use RefreshDatabase;

    /**
     * @param  array<string, mixed>  $args
     */
    private function adapter(string $method, array $args)
    {
        return $this->bridge('POST', 'call', ['service' => 'medialibrary', 'method' => $method, 'args' => $args]);
    }

    public function test_the_schema_describes_the_generated_adapter(): void
    {
        $schema = $this->bridge('GET', 'schema')->assertOk()->json('result');
        $methods = $schema['services']['medialibrary']['methods'];

        $this->assertSame(['addMedia', 'clearCollection', 'mediaCount'], array_keys($methods));
        $this->assertSame(['post', 'file', 'collection'], $methods['addMedia']['params']['x-cognate-order']);
        $this->assertSame(['$ref' => '#/$defs/AddedMedia'], $methods['addMedia']['returns']);
        $this->assertTrue($methods['mediaCount']['idempotent']);
    }

    public function test_the_adapter_calls_the_package(): void
    {
        $post = Post::query()->create(['title' => 'Photos']);
        $ref = ['type' => 'post', 'id' => $post->id];
        file_put_contents($this->inbox.'/photo.txt', 'not really a photo');

        $added = $this->adapter('addMedia', ['post' => $ref, 'file' => 'photo.txt', 'collection' => 'photos'])
            ->assertOk()->json('result');
        $this->assertSame('photo.txt', $added['file_name']);
        $this->assertSame('photos', $added['collection_name']);
        $this->assertSame(18, $added['size']);
        $this->assertIsInt($added['id']);
        $this->assertFileDoesNotExist($this->inbox.'/photo.txt', 'medialibrary moved the file');

        $this->adapter('mediaCount', ['post' => $ref, 'collection' => 'photos'])->assertOk()->assertJsonPath('result', 1);
        $this->adapter('clearCollection', ['post' => $ref, 'collection' => 'photos'])->assertOk()->assertJsonPath('result', null);
        $this->adapter('mediaCount', ['post' => $ref, 'collection' => 'photos'])->assertOk()->assertJsonPath('result', 0);
    }

    public function test_inbox_files_stay_in_the_inbox(): void
    {
        $post = Post::query()->create(['title' => 'Photos']);
        $ref = ['type' => 'post', 'id' => $post->id];
        file_put_contents(dirname($this->inbox).'/outside.txt', 'x');

        foreach (['../outside.txt', '/etc/passwd', '.hidden', 'missing.txt', 'a/b.txt'] as $file) {
            $this->adapter('addMedia', ['post' => $ref, 'file' => $file])
                ->assertStatus(422)->assertJsonPath('error.code', 'invalid_arguments');
        }
        $this->assertFileExists(dirname($this->inbox).'/outside.txt');
        unlink(dirname($this->inbox).'/outside.txt');
    }
}
