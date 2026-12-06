<?php

namespace Tests\Feature;

use Illuminate\Foundation\Testing\DatabaseMigrations;
use Illuminate\Support\Facades\DB;
use Illuminate\Testing\TestResponse;
use Tests\TestCase;

/**
 * What PHP answers and writes when it binds a null, a bool, a whole float, text or a list: in
 * whereIn() and whereNotIn() lists on a text and an integer column, in where() and in writes.
 * Each test makes one request (the differential test replays it on the generated app); the
 * bodies are asserted byte for byte.
 */
class KilnTest extends TestCase
{
    use DatabaseMigrations;

    private const SERVER_ERROR = "{\n    \"message\": \"Server Error\"\n}";

    protected function setUp(): void
    {
        parent::setUp();

        DB::table('glazes')->insert([
            ['code' => 'CELADON', 'batch' => '1', 'cone' => 6, 'retired' => false, 'created_at' => '2026-01-05 09:00:00', 'updated_at' => '2026-01-05 09:00:00'],
            ['code' => 'TENMOKU', 'batch' => '0', 'cone' => 10, 'retired' => false, 'created_at' => '2026-01-05 09:00:00', 'updated_at' => '2026-01-05 09:00:00'],
            ['code' => 'SHINO', 'batch' => '2', 'cone' => 6, 'retired' => false, 'created_at' => '2026-01-05 09:00:00', 'updated_at' => '2026-01-05 09:00:00'],
            ['code' => 'ASH', 'batch' => null, 'cone' => 1, 'retired' => false, 'created_at' => '2026-01-05 09:00:00', 'updated_at' => '2026-01-05 09:00:00'],
        ]);
    }

    /** The body first (a failure prints PHP's bytes), then the status and the content type. */
    private function assertAnswer(TestResponse $response, int $status, string $body): void
    {
        $response->assertContent($body)
            ->assertStatus($status)
            ->assertHeader('Content-Type', 'application/json');
    }

    private function retired(): int
    {
        return DB::table('glazes')->where('retired', true)->count();
    }

    private function ash(string $column): mixed
    {
        return DB::table('glazes')->where('code', 'ASH')->value($column);
    }

    // `code in ('CELADON', 7)`: one row; `code not in ('CELADON', NULL)`: never true.
    public function test_a_literal_list_with_an_integer_and_a_null(): void
    {
        $this->assertAnswer($this->getJson('/api/glazes/mixed'), 200, '{"in":1,"not_in_with_null":0}');
    }

    // `code in ('CELADON', NULL)`, `code not in ('CELADON', NULL)`.
    public function test_codes_with_a_null(): void
    {
        $this->assertAnswer($this->getJson('/api/glazes/codes/with-null'), 200, '{"in":1,"not_in":0}');
    }

    // `code in (NULL)` and `code not in (NULL)`: no row either way (not an empty list).
    public function test_codes_only_a_null(): void
    {
        $this->assertAnswer($this->getJson('/api/glazes/codes/only-null'), 200, '{"in":0,"not_in":0}');
    }

    // true is bound as the integer 1: `batch in (1)` is the batch '1'.
    public function test_batches_true(): void
    {
        $this->assertAnswer($this->getJson('/api/glazes/batches/true'), 200, '{"in":1,"not_in":2}');
    }

    // false is bound as 0, the float 2.0 as its string "2".
    public function test_batches_false_and_a_whole_float(): void
    {
        $this->assertAnswer($this->getJson('/api/glazes/batches/false-and-float'), 200, '{"in":2,"not_in":1}');
    }

    // "Nested arrays may not be passed to whereIn method." (InvalidArgumentException).
    public function test_batches_a_list_in_the_list(): void
    {
        $this->assertAnswer($this->getJson('/api/glazes/batches/nested'), 500, self::SERVER_ERROR);
    }

    // whereIn() on an integer column: `cone in (6, NULL)`, `cone not in (6, NULL)`.
    public function test_cones_with_a_null(): void
    {
        $this->assertAnswer($this->getJson('/api/glazes/cones/with-null'), 200, '{"in":2,"not_in":0}');
    }

    // true and false are bound as 1 and 0, the float 10.0 as its string "10".
    public function test_cones_bools_and_a_whole_float(): void
    {
        $this->assertAnswer($this->getJson('/api/glazes/cones/bools-and-float'), 200, '{"in":2,"not_in":2}');
    }

    // where('batch', true): `batch = 1`, the batch '1' (not `batch is null`).
    public function test_by_batch_true(): void
    {
        $this->assertAnswer($this->getJson('/api/glazes/by-batch/true'), 200, '{"codes":["CELADON"]}');
    }

    // where('batch', 2.0): `batch = '2'`.
    public function test_by_batch_a_whole_float(): void
    {
        $this->assertAnswer($this->getJson('/api/glazes/by-batch/float'), 200, '{"codes":["SHINO"]}');
    }

    // where('cone', true): `cone = 1`.
    public function test_by_cone_true(): void
    {
        $this->assertAnswer($this->getJson('/api/glazes/by-cone/true'), 200, '{"codes":["ASH"]}');
    }

    // where('cone', 'x'): the database can't read 'x' as an integer (a QueryException).
    public function test_by_cone_text_that_is_not_a_number(): void
    {
        $this->assertAnswer($this->getJson('/api/glazes/by-cone/text'), 500, self::SERVER_ERROR);
    }

    // false written to an integer column by the model's update(): 0.
    public function test_refire_false(): void
    {
        $this->assertAnswer($this->postJson('/api/glazes/ASH/refire'), 200, '{"zero":1}');
        $this->assertSame(0, $this->ash('cone'));
    }

    // false written to a text column by the model's update(): '0', not ''.
    public function test_rebatch_false(): void
    {
        $this->assertAnswer($this->postJson('/api/glazes/ASH/rebatch'), 200, '{"zero":2}');
        $this->assertSame('0', $this->ash('batch'));
    }

    // The write: a null among the kept codes retires nothing.
    public function test_retire_keeps_a_null(): void
    {
        $this->assertAnswer($this->postJson('/api/glazes/retire/with-null'), 200, '{"retired":0}');
        $this->assertSame(0, $this->retired());
    }

    public function test_retire_keeps_one(): void
    {
        $this->assertAnswer($this->postJson('/api/glazes/retire/one'), 200, '{"retired":3}');
        $this->assertSame(3, $this->retired());
    }
}
