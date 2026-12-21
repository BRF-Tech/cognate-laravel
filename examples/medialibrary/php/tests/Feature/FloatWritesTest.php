<?php

namespace Tests\Feature;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Schema;
use Tests\TestCase;

/**
 * The value a PHP float leaves in a database column when Eloquent or the query builder writes it, on
 * SQLite and PostgreSQL (php/tests/fixtures/float-writes.json), from the installed Laravel itself.
 *
 * Laravel binds a float as text (Connection::bindValues: PDO::PARAM_STR for anything not an int),
 * so the column receives the text PHP makes of the float, and each column type keeps, parses or
 * rounds that text its own way. Per value and driver:
 * `create`: Model::create([column => value]) on every column, each in its own row: a double column
 * (SQLite REAL affinity, PostgreSQL double precision) with a `float` cast, a `double` cast, a
 * `decimal:4` cast and none; an unconstrained numeric column (SQLite NUMERIC affinity, PostgreSQL
 * numeric) with a `float` cast, a `decimal:4` cast and none; a decimal(8,2) column with a `decimal:2`
 * cast, a `float` cast and none; a string column (SQLite TEXT affinity, PostgreSQL character varying)
 * with a `float` cast, a `decimal:4` cast and none. `stored` is the column's type and text as the
 * database holds it, `read` what a fresh model reads, or `thrown`.
 * `update`: the same through $model->update([column => value]) on a row created without it.
 * `insert` and `builder_update`: the query builder's insert() and update() (no model, so no cast) on
 * the four column types. `where`: rows found by where(column, value) on a row the builder wrote
 * with the value (`own`) and on one written with the float's exact text (`exact`). `increment`: the
 * query builder's increment(column, value) on a row the builder wrote with 0, on the four column
 * types. `model_increment`: $model->increment('d_float', value) on a model created with 0.0.
 *
 * COGNATE_FLOAT_WRITES_WRITE=1 writes this Laravel major and PHP version into the table instead of
 * comparing (a second major or PHP version must give the same results, or the write fails naming
 * the case; only a model read may differ between PHP versions, and is then kept per version). The
 * table records the Laravel, PHP, driver and PostgreSQL server versions that wrote it. The
 * PostgreSQL rows need a database (COGNATE_FLOAT_WRITES_PG_HOST, _PORT, _DATABASE, _USERNAME,
 * _PASSWORD): writing requires it; a check without it compares the SQLite rows only.
 */
class FloatWritesTest extends TestCase
{
    private const TABLE = __DIR__.'/../../../../../php/tests/fixtures/float-writes.json';

    private const SQLITE = 'float_writes';

    private const PGSQL = 'float_writes_pg';

    /** @var array<string, string|null> column => cast (null: none) */
    public const COLUMNS = [
        'd_float' => 'float',
        'd_double' => 'double',
        'd_plain' => null,
        'n_float' => 'float',
        'n_dec' => 'decimal:4',
        'n_plain' => null,
        'n82_dec' => 'decimal:2',
        'n82_plain' => null,
        't_float' => 'float',
        't_plain' => null,
        'd_dec' => 'decimal:4',
        'n82_float' => 'float',
        't_dec' => 'decimal:4',
    ];

    /** The paths whose cells carry a fresh model's read. */
    private const MODEL_PATHS = ['create', 'update', 'model_increment'];

    /** The column of each type without a cast: the ones the query builder writes. */
    private const PLAIN = ['d_plain', 'n_plain', 'n82_plain', 't_plain'];

    /** @var array<string, string> the settings PHP's float text depends on */
    private const INI = ['precision' => '14', 'serialize_precision' => '-1'];

    protected function setUp(): void
    {
        parent::setUp();

        config(['database.connections.'.self::SQLITE => ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => '']]);
        $host = getenv('COGNATE_FLOAT_WRITES_PG_HOST');
        if (is_string($host) && $host !== '') {
            config(['database.connections.'.self::PGSQL => [
                'driver' => 'pgsql',
                'host' => $host,
                'port' => (string) getenv('COGNATE_FLOAT_WRITES_PG_PORT'),
                'database' => (string) getenv('COGNATE_FLOAT_WRITES_PG_DATABASE'),
                'username' => (string) getenv('COGNATE_FLOAT_WRITES_PG_USERNAME'),
                'password' => (string) getenv('COGNATE_FLOAT_WRITES_PG_PASSWORD'),
                'charset' => 'utf8',
                'prefix' => '',
                'search_path' => 'public',
                'sslmode' => 'disable',
            ]]);
        }
        foreach ($this->drivers() as $connection) {
            Schema::connection($connection)->dropIfExists('float_rows');
            Schema::connection($connection)->create('float_rows', function (Blueprint $table) {
                $table->id();
                $table->string('label');
                $table->double('d_float')->nullable();
                $table->double('d_double')->nullable();
                $table->double('d_plain')->nullable();
                $table->decimal('n82_dec', 8, 2)->nullable();
                $table->decimal('n82_plain', 8, 2)->nullable();
                $table->string('t_float')->nullable();
                $table->string('t_plain')->nullable();
                $table->double('d_dec')->nullable();
                $table->decimal('n82_float', 8, 2)->nullable();
                $table->string('t_dec')->nullable();
            });
            foreach (['n_float', 'n_dec', 'n_plain'] as $column) {
                DB::connection($connection)->statement("alter table float_rows add column $column numeric");
            }
        }
    }

    protected function tearDown(): void
    {
        foreach ($this->drivers() as $connection) {
            Schema::connection($connection)->dropIfExists('float_rows');
        }

        parent::tearDown();
    }

    public function test_float_columns_are_stored_and_read_as_the_table_says(): void
    {
        $write = getenv('COGNATE_FLOAT_WRITES_WRITE') === '1';
        $major = (string) (int) app()->version();
        $old = is_file(self::TABLE) ? json_decode((string) file_get_contents(self::TABLE), true) : null;
        $drivers = $this->drivers();
        $this->assertSame(self::INI, ['precision' => ini_get('precision'), 'serialize_precision' => ini_get('serialize_precision')], 'the table holds the text PHP makes with its default settings');
        if ($write) {
            $this->assertSame([self::SQLITE, self::PGSQL], $drivers, 'writing the table needs the PostgreSQL rows too: set COGNATE_FLOAT_WRITES_PG_*');
        }

        $values = [];
        foreach ($drivers as $connection) {
            foreach (self::values() as [$label, $value]) {
                $values[] = $this->valueCase($connection, $label, $value);
            }
        }

        $php = 'php_'.PHP_MAJOR_VERSION.'.'.PHP_MINOR_VERSION;
        if ($write) {
            $produced = [];
            if ($old !== null && self::labels($old['values']) === self::labels($values)) {
                $earlier = array_key_exists($php, $old['produced']) ? [] : array_values(array_filter(array_keys($old['produced']), fn (string $k) => str_starts_with($k, 'php_')));
                foreach ($values as $i => $case) {
                    $values[$i] = self::merged($old['values'][$i], $case, $php, $earlier, "Laravel $major on PHP ".PHP_VERSION);
                }
                $produced = $old['produced'];
            }
            $produced['laravel_'.$major] = app()->version();
            $produced[$php] = PHP_VERSION;
            $produced['pgsql'] = DB::connection(self::PGSQL)->selectOne('show server_version')->server_version;
            $produced['drivers'][$php] = $this->driverVersions();
            ksort($produced['drivers']);
            ksort($produced);
            $table = [
                'format' => 'cognate.float-writes/1',
                'about' => 'The value a PHP float leaves in a database column, as the installed Laravel writes it: Laravel binds a float as text (PDO::PARAM_STR), so each column receives the text PHP makes of the float. `driver` = sqlite or pgsql; `value` = the float (`exact` = var_export with serialize_precision -1, `bound` = (string) with precision 14). `create` = Model::create([column => value]), each column in its own row; `update` = $model->update([column => value]) on a row created without it; `insert` and `builder_update` = the query builder\'s insert() and update() (no cast) on the columns without one; `increment` = the query builder\'s increment(column, value) on a row it wrote with 0, on the columns without a cast; `model_increment` = $model->increment(\'d_float\', value) on a model created with 0.0. Columns (`columns` = each one\'s cast): d_* double (SQLite REAL affinity, PostgreSQL double precision), n_* unconstrained numeric (SQLite NUMERIC affinity, PostgreSQL numeric), n82_* decimal(8,2), t_* string (SQLite TEXT affinity, PostgreSQL character varying). `stored` = [type, text] as the database holds it (SQLite typeof() and the value PDO reads, a float as var_export; PostgreSQL pg_typeof() and ::text), `read` = [get_debug_type, text] of what a fresh model reads (or {php_<version>: read} where PHP versions read it differently), `thrown` = class and message (the message up to its connection details). `where` = the rows where(column, value) finds on a row the builder wrote with the value (`own`) and on one written with `exact` as text (`exact`). `ini` = the PHP settings the text depends on. `produced` = the Laravel majors and PHP versions that wrote the table (each wrote the same rows but for the reads kept per version), the PostgreSQL server, and per PHP version the drivers (`drivers`: pdo_sqlite and the SQLite library, pdo_pgsql and libpq). Written and checked by examples/medialibrary/php/tests/Feature/FloatWritesTest.php.',
                'produced' => $produced,
                'ini' => self::INI,
                'columns' => self::COLUMNS,
                'values' => $values,
            ];
            file_put_contents(self::TABLE, json_encode($table, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE)."\n");
            $this->markTestSkipped('wrote the Laravel '.$major.' results to '.realpath(self::TABLE));
        }

        $this->assertNotNull($old, 'no table: write it first');
        $this->assertSame(self::COLUMNS, $old['columns']);
        $this->assertSame(self::INI, $old['ini']);
        $kept = array_values(array_filter($old['values'], fn (array $c) => in_array($c['driver'] === 'pgsql' ? self::PGSQL : self::SQLITE, $drivers, true)));
        $this->assertSame(array_map(fn (array $c) => self::forVersion($c, $php), $kept), $values);
    }

    /**
     * A row of the table with this run's: equal, or differing only in what a fresh model reads (PDO's
     * fetch type can change between PHP versions), which is then kept per PHP version: `read` becomes
     * {php_<version>: read}. Any other difference, or a read this PHP version already wrote
     * differently (another Laravel major), throws.
     *
     * @param  array<string, mixed>  $kept
     * @param  array<string, mixed>  $case
     * @param  list<string>  $earlier  the PHP versions that wrote the table, none if this one is among them
     * @return array<string, mixed>
     */
    private static function merged(array $kept, array $case, string $php, array $earlier, string $run): array
    {
        $fail = fn () => new \LogicException(self::labels([$case])[0].": $run differs from the table: ".json_encode([$kept, $case]));
        foreach (self::MODEL_PATHS as $path) {
            foreach ($case[$path] as $column => $cell) {
                if (! array_key_exists('read', $cell) || ! array_key_exists('read', $kept[$path][$column] ?? [])) {
                    continue;
                }
                $was = $kept[$path][$column]['read'];
                if (self::byVersion($was)) {
                    if (array_key_exists($php, $was) && $was[$php] !== $cell['read']) {
                        throw $fail();
                    }
                    $was[$php] = $cell['read'];
                    ksort($was);
                    $case[$path][$column]['read'] = $was;
                } elseif ($was !== $cell['read']) {
                    if ($earlier === []) {
                        throw $fail();
                    }
                    $read = array_fill_keys($earlier, $was);
                    $read[$php] = $cell['read'];
                    ksort($read);
                    $case[$path][$column]['read'] = $read;
                }
                $kept[$path][$column]['read'] = $case[$path][$column]['read'];
            }
        }
        if ($kept !== $case) {
            throw $fail();
        }

        return $case;
    }

    /**
     * A row with each per-version `read` resolved for this PHP version (null where the table has
     * none for it, which fails the check).
     *
     * @param  array<string, mixed>  $case
     * @return array<string, mixed>
     */
    private static function forVersion(array $case, string $php): array
    {
        foreach (self::MODEL_PATHS as $path) {
            foreach ($case[$path] as $column => $cell) {
                if (array_key_exists('read', $cell) && self::byVersion($cell['read'])) {
                    $case[$path][$column]['read'] = $cell['read'][$php] ?? null;
                }
            }
        }

        return $case;
    }

    private static function byVersion(mixed $read): bool
    {
        return is_array($read) && $read !== [] && str_starts_with((string) array_key_first($read), 'php_');
    }

    /**
     * The floats: [label, value]. Whole numbers and simple fractions, the exponent switches of
     * PHP's two texts, a subnormal, 15 to 17 significant digits, the non-finite values, then the
     * precision-14 switches and bounds, the largest and smallest normal floats, and the halfway
     * cases a decimal(8,2) column rounds.
     *
     * @return list<array{string, float}>
     */
    public static function values(): array
    {
        return [
            ['12.5', 12.5],
            ['0.1', 0.1],
            ['123456.78', 123456.78],
            ['-0.05', -0.05],
            ['12.0', 12.0],
            ['0.0', 0.0],
            ['-0.0', -0.0],
            ['100.0', 100.0],
            ['0.0001', 0.0001],
            ['0.00001', 0.00001],
            ['0.0000015', 0.0000015],
            ['1.5e-7', 1.5e-7],
            ['1e15', 1e15],
            ['1e16', 1e16],
            ['1e17', 1e17],
            ['1e20', 1e20],
            ['1e21', 1e21],
            ['1e300', 1e300],
            ['5e-324', 5e-324],
            ['1.2345678901234567e17', 1.2345678901234567e17],
            ['123456789012345.67', 123456789012345.67],
            ['0.30000000000000004', 0.30000000000000004],
            ['0.1 + 0.2', 0.1 + 0.2],
            ['1 / 3', 1 / 3],
            ['2 / 3', 2 / 3],
            ['NAN', NAN],
            ['INF', INF],
            ['-INF', -INF],
            ['1e13', 1e13],
            ['1e14', 1e14],
            ['99999999999999.0', 99999999999999.0],
            ['999999999999999.0', 999999999999999.0],
            ['-1e-5', -1e-5],
            ['-1.5e15', -1.5e15],
            ['9e-5', 9e-5],
            ['0.5', 0.5],
            ['-12.5', -12.5],
            ['1e25', 1e25],
            ['1e-7', 1e-7],
            ['PHP_FLOAT_MAX', PHP_FLOAT_MAX],
            ['PHP_FLOAT_MIN', PHP_FLOAT_MIN],
            ['0.005', 0.005],
            ['0.015', 0.015],
            ['2.675', 2.675],
            ['999999.995', 999999.995],
            ['-0.005', -0.005],
            ['0.125', 0.125],
        ];
    }

    /** @return array<string, mixed> */
    private function valueCase(string $connection, string $label, float $value): array
    {
        $db = DB::connection($connection);
        $case = [
            'driver' => $this->driverName($connection),
            'value' => $label,
            'exact' => var_export($value, true),
            'bound' => (string) $value,
            'create' => [],
            'update' => [],
            'insert' => [],
            'builder_update' => [],
            'where' => [],
            'increment' => [],
            'model_increment' => [],
        ];
        foreach (array_keys(self::COLUMNS) as $column) {
            $case['create'][$column] = $this->written($connection, $column, true, function () use ($connection, $column, $value) {
                return FloatRow::on($connection)->create(['label' => 'create', $column => $value])->id;
            });
            $case['update'][$column] = $this->written($connection, $column, true, function () use ($connection, $column, $value) {
                $row = FloatRow::on($connection)->create(['label' => 'update']);
                $row->update([$column => $value]);

                return $row->id;
            });
        }
        foreach (self::PLAIN as $column) {
            $case['insert'][$column] = $this->written($connection, $column, false, function () use ($db, $column, $value) {
                return $db->table('float_rows')->insertGetId(['label' => 'insert', $column => $value]);
            });
            $case['builder_update'][$column] = $this->written($connection, $column, false, function () use ($db, $column, $value) {
                $id = $db->table('float_rows')->insertGetId(['label' => 'builder update']);
                $db->table('float_rows')->where('id', $id)->update([$column => $value]);

                return $id;
            });
            $case['where'][$column] = [
                'own' => $this->found($connection, $column, $value, $value),
                'exact' => $this->found($connection, $column, $case['exact'], $value),
            ];
            $case['increment'][$column] = $this->written($connection, $column, false, function () use ($db, $column, $value) {
                $id = $db->table('float_rows')->insertGetId(['label' => 'increment', $column => 0]);
                $db->table('float_rows')->where('id', $id)->increment($column, $value);

                return $id;
            });
        }
        $case['model_increment']['d_float'] = $this->written($connection, 'd_float', true, function () use ($connection, $value) {
            $row = FloatRow::on($connection)->create(['label' => 'model increment', 'd_float' => 0.0]);
            $row->increment('d_float', $value);

            return $row->id;
        });

        return $case;
    }

    /**
     * Runs a write that returns the row's id, then reads the column back raw and, for a model write,
     * through a fresh model.
     *
     * @return array<string, mixed>
     */
    private function written(string $connection, string $column, bool $model, \Closure $write): array
    {
        try {
            $id = (int) $write();
        } catch (\Throwable $e) {
            return ['thrown' => self::thrown($e)];
        }
        $out = ['stored' => $this->stored($connection, $id, $column)];
        if ($model) {
            try {
                $read = FloatRow::on($connection)->findOrFail($id)->getAttribute($column);
                $out['read'] = [get_debug_type($read), self::text($read)];
            } catch (\Throwable $e) {
                $out['read'] = ['thrown' => self::thrown($e)];
            }
        }

        return $out;
    }

    /** @return int|array<string, mixed> the rows where(column, value) finds on a row the builder wrote with `$stored` */
    private function found(string $connection, string $column, float|string $stored, float $value): int|array
    {
        try {
            $db = DB::connection($connection);
            $id = $db->table('float_rows')->insertGetId(['label' => 'where', $column => $stored]);

            return $db->table('float_rows')->where('id', $id)->where($column, $value)->count();
        } catch (\Throwable $e) {
            return ['thrown' => self::thrown($e)];
        }
    }

    /** @return array{string, string|null} the column's type and text as the database holds it */
    private function stored(string $connection, int $id, string $column): array
    {
        if ($connection === self::PGSQL) {
            $row = DB::connection($connection)->selectOne("select pg_typeof($column)::text as t, $column::text as v from float_rows where id = ?", [$id]);

            return [$row->t, $row->v];
        }
        $row = DB::connection($connection)->selectOne("select typeof($column) as t, $column as v from float_rows where id = ?", [$id]);

        return [$row->t, self::text($row->v)];
    }

    private static function text(mixed $value): ?string
    {
        return match (true) {
            $value === null => null,
            is_float($value), is_bool($value) => var_export($value, true),
            default => (string) $value,
        };
    }

    /** @return list<string> the connections this run writes: SQLite, and PostgreSQL when configured */
    private function drivers(): array
    {
        return config('database.connections.'.self::PGSQL) === null ? [self::SQLITE] : [self::SQLITE, self::PGSQL];
    }

    private function driverName(string $connection): string
    {
        return $connection === self::PGSQL ? 'pgsql' : 'sqlite';
    }

    /** @return array{sqlite: string, pgsql: string} the PDO drivers and the libraries under them */
    private function driverVersions(): array
    {
        return [
            'pgsql' => 'pdo_pgsql '.phpversion('pdo_pgsql').', libpq '.DB::connection(self::PGSQL)->getPdo()->getAttribute(\PDO::ATTR_CLIENT_VERSION),
            'sqlite' => 'pdo_sqlite '.phpversion('pdo_sqlite').', SQLite '.DB::connection(self::SQLITE)->selectOne('select sqlite_version() as v')->v,
        ];
    }

    /** @return array{class: string, message: string} the message without the connection details Laravel appends */
    private static function thrown(\Throwable $e): array
    {
        $message = $e->getMessage();
        $cut = strpos($message, ' (Connection: ');

        return ['class' => get_class($e), 'message' => $cut === false ? $message : substr($message, 0, $cut)];
    }

    /**
     * @param  list<array<string, mixed>>  $cases
     * @return list<string>
     */
    private static function labels(array $cases): array
    {
        return array_map(fn (array $c) => $c['driver'].': '.$c['value'], $cases);
    }
}

class FloatRow extends Model
{
    protected $table = 'float_rows';

    protected $guarded = [];

    public $timestamps = false;

    protected function casts(): array
    {
        return array_filter(FloatWritesTest::COLUMNS);
    }
}
