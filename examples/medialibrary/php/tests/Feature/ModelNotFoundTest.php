<?php

namespace Tests\Feature;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\ModelNotFoundException;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Schema;
use Tests\TestCase;

/**
 * The shared ModelNotFoundException messages (php/tests/fixtures/model-not-found.json): what
 * Eloquent throws when `findOrFail($key)`, `firstOrFail()` or `refresh()` finds no row, from the
 * installed Laravel itself. `Builder::findOrFail` passes the key to
 * `ModelNotFoundException::setModel($model, $ids)` as the app gave it (`Builder.php:658-683`),
 * and the message is `No query results for model [X]`, then a space and `implode(', ', $ids)`,
 * or `.` without ids (`ModelNotFoundException.php:36-51`). Both runtimes' tests carry the same
 * table (Rust: errors.rs; Go: php/php_test.go), so this test keeps it PHP's on each major the
 * bridge workflow runs.
 *
 * COGNATE_MODEL_NOT_FOUND_WRITE=1 writes the table instead of comparing.
 */
class ModelNotFoundTest extends TestCase
{
    private const TABLE = __DIR__.'/../../../../../php/tests/fixtures/model-not-found.json';

    private const CONNECTION = 'model_not_found';

    protected function setUp(): void
    {
        parent::setUp();

        config(['database.connections.'.self::CONNECTION => ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => '']]);
        Schema::connection(self::CONNECTION)->create('missing_packets', function (Blueprint $table) {
            $table->id();
        });
        Schema::connection(self::CONNECTION)->create('missing_labels', function (Blueprint $table) {
            $table->string('code')->primary();
        });
    }

    public function test_eloquent_throws_each_message_as_the_table_says(): void
    {
        $write = getenv('COGNATE_MODEL_NOT_FOUND_WRITE') === '1';
        $cases = [];
        foreach (self::finds() as [$model, $key]) {
            $cases[] = self::thrown('findOrFail', $key, fn () => $model::findOrFail($key));
        }
        $cases[] = self::thrown('firstOrFail', null, fn () => MissingPacket::query()->where('id', 9)->firstOrFail());
        DB::connection(self::CONNECTION)->table('missing_packets')->insert(['id' => 1]);
        $packet = MissingPacket::query()->findOrFail(1);
        DB::connection(self::CONNECTION)->table('missing_packets')->delete();
        $cases[] = self::thrown('refresh', null, fn () => $packet->refresh());

        if ($write) {
            $table = [
                'format' => 'cognate.model-not-found/1',
                'about' => 'Eloquent\'s ModelNotFoundException when findOrFail($key), firstOrFail() or refresh() finds no row: Builder::findOrFail passes the key to ModelNotFoundException::setModel($model, $ids) as the app gave it (Builder.php:658-683), and the message is "No query results for model [X]", then a space and implode(\', \', $ids), or "." without ids (ModelNotFoundException.php:36-51). `key_kind` is the key\'s PHP type and `key` its text (a float as json_encode writes it; null and the keyless calls ""). Written and checked by examples/medialibrary/php/tests/Feature/ModelNotFoundTest.php; the Rust runtime (errors.rs) and the Go runtime (php/php_test.go) carry the same table.',
                'produced' => ['laravel' => app()->version()],
                'cases' => $cases,
            ];
            file_put_contents(self::TABLE, json_encode($table, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE)."\n");
            $this->markTestSkipped('wrote '.realpath(self::TABLE));
        }

        $table = json_decode((string) file_get_contents(self::TABLE), true);
        $this->assertSame($table['cases'], $cases);
    }

    /**
     * The keys `findOrFail()` is called with, on a model with an integer key and on one with a
     * string key. The tables are empty: no key matches.
     *
     * @return list<array{class-string<Model>, mixed}>
     */
    private static function finds(): array
    {
        return [
            [MissingPacket::class, 9],
            [MissingPacket::class, -9],
            [MissingPacket::class, '9'],
            [MissingPacket::class, '09'],
            [MissingPacket::class, ' 9'],
            [MissingPacket::class, '9 '],
            [MissingPacket::class, '+9'],
            [MissingPacket::class, 'abc'],
            [MissingPacket::class, ''],
            [MissingPacket::class, null],
            [MissingPacket::class, true],
            [MissingPacket::class, false],
            [MissingPacket::class, 9.5],
            [MissingPacket::class, 0.1 + 0.2],
            [MissingPacket::class, 1.0e25],
            [MissingLabel::class, 'abc'],
            [MissingLabel::class, '05'],
            [MissingLabel::class, 5],
        ];
    }

    /**
     * The exception `$call` throws, as a case of the table.
     *
     * @return array{call: string, class: string, key_kind: string, key: string, message: string}
     */
    private static function thrown(string $call, mixed $key, callable $run): array
    {
        try {
            $run();
        } catch (ModelNotFoundException $e) {
            return [
                'call' => $call,
                'class' => $e->getModel(),
                'key_kind' => get_debug_type($key),
                'key' => match (true) {
                    is_float($key) => json_encode($key),
                    is_bool($key) => $key ? 'true' : 'false',
                    default => (string) $key,
                },
                'message' => $e->getMessage(),
            ];
        }
        throw new \LogicException("$call found a row");
    }
}

class MissingPacket extends Model
{
    protected $connection = 'model_not_found';

    protected $table = 'missing_packets';

    public $timestamps = false;
}

class MissingLabel extends Model
{
    protected $connection = 'model_not_found';

    protected $table = 'missing_labels';

    protected $primaryKey = 'code';

    protected $keyType = 'string';

    public $incrementing = false;

    public $timestamps = false;
}
