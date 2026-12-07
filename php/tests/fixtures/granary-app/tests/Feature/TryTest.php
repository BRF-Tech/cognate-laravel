<?php

namespace Tests\Feature;

use Illuminate\Foundation\Testing\DatabaseMigrations;
use Illuminate\Support\Facades\DB;
use Tests\TestCase;

/**
 * try/catch in a handler, PHP's answers (Laravel 13, PostgreSQL, APP_DEBUG=false). One packet,
 * id 1, TOM-1; id 9 is missing. Each case once where the block succeeds and once where it
 * throws; the bodies are PHP's, byte for byte (crates/cognate-gen/tests/fixtures/granary-app/
 * http-cases.json lists them).
 */
class TryTest extends TestCase
{
    use DatabaseMigrations;

    protected function setUp(): void
    {
        parent::setUp();

        $at = '2024-03-20 09:00:00';
        DB::table('members')->insert(['name' => 'Ada', 'handle' => 'ada', 'joined_at' => $at, 'created_at' => $at, 'updated_at' => $at]);
        DB::table('packets')->insert(['member_id' => 1, 'variety' => 'Seed', 'code' => 'TOM-1', 'status' => 'out', 'lent_at' => $at, 'due_at' => $at, 'created_at' => $at, 'updated_at' => $at]);
    }

    public function test_exact(): void
    {
        $this->getJson('/api/try/exact/1')->assertOk()->assertExactJson(['code' => 'TOM-1']);
        $this->getJson('/api/try/exact/9')->assertStatus(404)->assertExactJson(['missing' => 9]);
    }

    public function test_parent(): void
    {
        $this->getJson('/api/try/parent/1')->assertOk()->assertExactJson(['code' => 'TOM-1']);
        $this->getJson('/api/try/parent/9')->assertStatus(409)
            ->assertExactJson(['caught' => 'runtime', 'message' => 'No query results for model [App\\Models\\Packet] 9']);
    }

    public function test_order(): void
    {
        $this->getJson('/api/try/order/1')->assertOk()->assertExactJson(['code' => 'TOM-1']);
        $this->getJson('/api/try/order/9')->assertStatus(409)->assertExactJson(['caught' => 'runtime']);
    }

    public function test_multi(): void
    {
        $this->getJson('/api/try/multi/1')->assertOk()->assertExactJson(['code' => 'TOM-1']);
        $this->getJson('/api/try/multi/9')->assertStatus(404)
            ->assertExactJson(['caught' => 'either', 'message' => 'No query results for model [App\\Models\\Packet] 9']);
    }

    public function test_uncaught(): void
    {
        $this->getJson('/api/try/uncaught/1')->assertOk()->assertExactJson(['code' => 'TOM-1']);
        $this->getJson('/api/try/uncaught/9')->assertStatus(404)
            ->assertExactJson(['message' => 'No query results for model [App\\Models\\Packet] 9']);
        $this->get('/api/try/uncaught/9')->assertStatus(404);
    }

    public function test_rethrow(): void
    {
        $this->getJson('/api/try/rethrow/1')->assertOk()->assertExactJson(['code' => 'TOM-1']);
        $this->getJson('/api/try/rethrow/9')->assertStatus(404)
            ->assertExactJson(['message' => 'No query results for model [App\\Models\\Packet] 9']);
    }

    public function test_replace(): void
    {
        $this->getJson('/api/try/replace/1')->assertOk()->assertExactJson(['code' => 'TOM-1']);
        $this->getJson('/api/try/replace/9')->assertStatus(500)->assertExactJson(['message' => 'Server Error']);
    }

    public function test_aborted(): void
    {
        $this->getJson('/api/try/aborted/1')->assertOk()->assertExactJson(['code' => 'TOM-1']);
        $this->getJson('/api/try/aborted/9')->assertStatus(404)->assertExactJson(['caught' => 'model']);
        $this->getJson('/api/try/aborted/101')->assertStatus(418)->assertExactJson(['caught' => 'http', 'message' => 'Too far.']);
    }

    public function test_database(): void
    {
        $this->getJson('/api/try/database?id=1')->assertOk()->assertExactJson(['found' => true]);
        $this->getJson('/api/try/database?id=9')->assertOk()->assertExactJson(['found' => false]);
        $this->getJson('/api/try/database?id=abc')->assertStatus(400)->assertExactJson(['caught' => 'query']);
    }

    public function test_anything(): void
    {
        $this->getJson('/api/try/anything/1')->assertOk()->assertExactJson(['code' => 'TOM-1']);
        $this->getJson('/api/try/anything/9')->assertStatus(404)
            ->assertExactJson(['caught' => 'throwable', 'message' => 'No query results for model [App\\Models\\Packet] 9']);
    }
}
