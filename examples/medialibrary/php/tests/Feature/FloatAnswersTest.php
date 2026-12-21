<?php

namespace Tests\Feature;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Http\Request;
use Illuminate\Routing\Router;
use Illuminate\Support\Facades\Blade;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Schema;
use Tests\TestCase;

/**
 * What PHP answers when a float reaches a response (php/tests/fixtures/float-answers.json), from
 * the installed Laravel itself: the response Router::toResponse() makes of a controller's return
 * value (status, the exact Content-Type header, body), or what it throws (the app then answers 500).
 *
 * PHP writes a float two ways: json_encode() with serialize_precision -1 (the shortest text that
 * reads back, `12` for 12.0; NAN and INF throw), and (string) with precision 14 (`0.33333333333333`,
 * `1.0E+25`). Per row, the shapes a float takes in a response:
 * `json` ['v' => x] (a JSON response), `plain` return x, `string` return (string) x, `interpolated`
 * return "v={x}", `concat` return 'v=' . x, `encoded` return json_encode(['v' => x]), `blade_echo`
 * Blade's {{ x }}, `blade_json` Blade's @json(x); a model row also `show` (the model's JSON, its
 * visible attributes the key and the column).
 * `values`: the floats of float-writes.json (FloatWritesTest::values()), no database.
 * `columns`: PostgreSQL rows a model reads, per column (double precision, numeric(8,2), numeric
 * and real, with a `float` cast and without one) and stored text: `stored` = [pg_typeof, ::text],
 * `read` = [get_debug_type, text] of the attribute, then the shapes of the attribute.
 * `returns`: a controller returning an int, a bool or null (`plain`).
 *
 * COGNATE_FLOAT_ANSWERS_WRITE=1 writes this Laravel major and PHP version into the table instead
 * of comparing (a second major or PHP version must give the same answers, or the write fails
 * naming the row; a cell that differs between PHP versions is kept per version). The `columns`
 * rows need PostgreSQL (COGNATE_FLOAT_WRITES_PG_HOST, _PORT, _DATABASE, _USERNAME, _PASSWORD, as
 * FloatWritesTest): writing requires it; a check without it compares `values` and `returns` only.
 */
class FloatAnswersTest extends TestCase
{
    private const TABLE = __DIR__.'/../../../../../php/tests/fixtures/float-answers.json';

    private const PGSQL = 'float_answers_pg';

    /** @var array<string, array{string, string|null, string}> column => [type, cast (null: none), its stored texts] */
    public const COLUMNS = [
        'd_float' => ['double precision', 'float', 'DOUBLE'],
        'd_plain' => ['double precision', null, 'DOUBLE'],
        'n82_float' => ['numeric(8,2)', 'float', 'N82'],
        'n_float' => ['numeric', 'float', 'NUMERIC'],
        'n_plain' => ['numeric', null, 'NUMERIC'],
        'r_float' => ['real', 'float', 'REAL'],
        'r_plain' => ['real', null, 'REAL'],
    ];

    /** Texts PostgreSQL parses into a double precision column (null: NULL). */
    private const DOUBLE = [
        '12.5', '0.1', '123456.78', '-0.05', '12', '0', '-0', '100', null, '0.0001', '1e-05', '1.5e-06',
        '1e+15', '1e+16', '1e+17', '1.2345678901234567e+17', '1e+21', '1e+300', '5e-324', '0.30000000000000004',
        'NaN', 'Infinity', '-Infinity', '1e+25', '1e-07', '1e+13', '1e+14', '99999999999999', '999999999999999',
        '0.3333333333333333', '0.6666666666666666', '123456789012345.67', '1.5e-07', '1e+20', '-1e-05',
        '-1.5e+15', '9e-05', '1.7976931348623157e+308', '2.2250738585072014e-308', '0.5', '-12.5',
    ];

    /** Texts for a numeric(8,2) column. */
    private const N82 = [
        '12.50', '0.10', '123456.78', '-0.05', '12.00', '0.00', '-0.00', '100.00', null, 'NaN', '999999.99',
        '0.01', '-999999.99', '0.005',
    ];

    /** Texts for an unconstrained numeric column. */
    private const NUMERIC = [
        '12.50', '0.10', '0.30000000000000004', '1000000000000000', '10000000000000000', '100000000000000000',
        '123456789012345678901234567890', null, '0.333333333333333333333', '-0', '0.00001', '0.0000015', 'NaN',
        'Infinity', '-Infinity', '0.0000001', '12', '99999999999999', '999999999999999', '123456789012345.67',
        '1e-20', '0.1000000000000000055511151231257827',
        '1.00000000000000011102230246251565404236316680908203125',
    ];

    /** Texts for a real column. */
    private const REAL = [
        '12.5', '0.1', '0.33333334', '1e-05', '1e+15', '16777217', '3.4028235e+38', '1.4e-45', 'NaN', 'Infinity',
        '-Infinity', '-0', null, '0.3',
    ];

    /** @var list<array{string, int|bool|null}> what `returns` returns */
    private const RETURNS = [['5', 5], ['0', 0], ['-3', -3], ['true', true], ['false', false], ['null', null]];

    /** @var array<string, string> the settings PHP's float text depends on */
    private const INI = ['precision' => '14', 'serialize_precision' => '-1'];

    protected function setUp(): void
    {
        parent::setUp();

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
            Schema::connection(self::PGSQL)->dropIfExists('float_answers');
            Schema::connection(self::PGSQL)->create('float_answers', function (Blueprint $table) {
                $table->id();
            });
            foreach (self::COLUMNS as $column => [$type]) {
                DB::connection(self::PGSQL)->statement("alter table float_answers add column $column $type");
            }
        }
    }

    protected function tearDown(): void
    {
        if ($this->withPostgres()) {
            Schema::connection(self::PGSQL)->dropIfExists('float_answers');
        }

        parent::tearDown();
    }

    public function test_floats_in_responses_are_answered_as_the_table_says(): void
    {
        $write = getenv('COGNATE_FLOAT_ANSWERS_WRITE') === '1';
        $major = (string) (int) app()->version();
        $old = is_file(self::TABLE) ? json_decode((string) file_get_contents(self::TABLE), true) : null;
        $this->assertSame(self::INI, ['precision' => ini_get('precision'), 'serialize_precision' => ini_get('serialize_precision')], 'the table holds the text PHP makes with its default settings');
        if ($write) {
            $this->assertTrue($this->withPostgres(), 'writing the table needs the PostgreSQL rows too: set COGNATE_FLOAT_WRITES_PG_*');
        }

        $sections = ['values' => $this->valueRows(), 'returns' => $this->returnRows()];
        if ($this->withPostgres()) {
            $sections['columns'] = $this->columnRows();
        }

        $php = 'php_'.PHP_MAJOR_VERSION.'.'.PHP_MINOR_VERSION;
        if ($write) {
            $produced = [];
            if ($old !== null && self::sameLabels($old, $sections)) {
                $earlier = array_key_exists($php, $old['produced']) ? [] : array_values(array_filter(array_keys($old['produced']), fn (string $k) => str_starts_with($k, 'php_')));
                foreach ($sections as $name => $rows) {
                    foreach ($rows as $i => $row) {
                        $sections[$name][$i] = self::merged($old[$name][$i], $row, $php, $earlier, "Laravel $major on PHP ".PHP_VERSION);
                    }
                }
                $produced = $old['produced'];
            }
            $produced['laravel_'.$major] = app()->version();
            $produced[$php] = PHP_VERSION;
            $produced['pgsql'] = DB::connection(self::PGSQL)->selectOne('show server_version')->server_version;
            $produced['drivers'][$php] = 'pdo_pgsql '.phpversion('pdo_pgsql').', libpq '.DB::connection(self::PGSQL)->getPdo()->getAttribute(\PDO::ATTR_CLIENT_VERSION);
            ksort($produced['drivers']);
            ksort($produced);
            $table = [
                'format' => 'cognate.float-answers/1',
                'about' => 'What PHP answers when a float reaches a response, as the installed Laravel answers it: the response Router::toResponse() makes of a controller\'s return value (`status`, `content_type` = the exact Content-Type header, `body`), or `thrown` (class and message; the app then answers 500). Shapes: `json` = [\'v\' => x] (a JSON response), `plain` = return x, `string` = return (string) x, `interpolated` = return "v={x}", `concat` = return \'v=\' . x, `encoded` = return json_encode([\'v\' => x]), `blade_echo` = Blade {{ x }}, `blade_json` = Blade @json(x), `show` = the model\'s JSON (visible: the key and the column). `values` = the floats of float-writes.json (`value` = the label there, `exact` = var_export with serialize_precision -1), no database. `columns` = PostgreSQL rows a model reads (`columns_types` = each column\'s type and cast): `stored` = [pg_typeof, ::text] (null text = NULL), `cells.read` = [get_debug_type, text] of the attribute (a float as var_export), then the shapes of the attribute. `returns` = a controller returning an int, a bool or null. A cell that differs between PHP versions is {php_<version>: cell}. `ini` = the PHP settings the text depends on. `produced` = the Laravel majors and PHP versions that wrote the table (each gave the same answers but for the cells kept per version), the PostgreSQL server and per PHP version its driver. Written and checked by examples/medialibrary/php/tests/Feature/FloatAnswersTest.php.',
                'produced' => $produced,
                'ini' => self::INI,
                'columns_types' => self::COLUMNS,
            ] + $sections;
            file_put_contents(self::TABLE, json_encode($table, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE)."\n");
            $this->markTestSkipped('wrote the Laravel '.$major.' results to '.realpath(self::TABLE));
        }

        $this->assertNotNull($old, 'no table: write it first');
        $this->assertSame(self::COLUMNS, $old['columns_types']);
        $this->assertSame(self::INI, $old['ini']);
        foreach ($sections as $name => $rows) {
            $this->assertSame(array_map(fn (array $r) => self::forVersion($r, $php), $old[$name]), $rows, "section $name");
        }
    }

    /** @return list<array<string, mixed>> the floats of float-writes.json in every shape */
    private function valueRows(): array
    {
        $rows = [];
        foreach (FloatWritesTest::values() as [$label, $value]) {
            $rows[] = ['value' => $label, 'exact' => var_export($value, true), 'cells' => $this->shapes(fn () => $value)];
        }

        return $rows;
    }

    /** @return list<array<string, mixed>> */
    private function returnRows(): array
    {
        $rows = [];
        foreach (self::RETURNS as [$label, $value]) {
            $rows[] = ['value' => $label, 'cells' => ['plain' => $this->answer(fn () => $value)]];
        }

        return $rows;
    }

    /** @return list<array<string, mixed>> per column and stored text: what a model reads and answers */
    private function columnRows(): array
    {
        $db = DB::connection(self::PGSQL);
        $rows = [];
        foreach (self::COLUMNS as $column => [$type, $cast, $texts]) {
            foreach (constant(self::class.'::'.$texts) as $text) {
                $id = $db->table('float_answers')->insertGetId([$column => $text]);
                $stored = $db->selectOne("select pg_typeof($column)::text as t, $column::text as v from float_answers where id = ?", [$id]);
                $model = FloatAnswerRow::on(self::PGSQL)->findOrFail($id)->setVisible(['id', $column]);
                try {
                    $read = $model->getAttribute($column);
                    $cells = ['read' => [get_debug_type($read), self::text($read)]];
                } catch (\Throwable $e) {
                    $cells = ['read' => ['thrown' => self::thrown($e)]];
                }
                $cells['show'] = $this->answer(fn () => $model);
                $cells += $this->shapes(fn () => $model->getAttribute($column));
                $rows[] = ['column' => $column, 'stored' => [$stored->t, $stored->v], 'cells' => $cells];
            }
        }

        return $rows;
    }

    /**
     * @param  \Closure(): mixed  $get  the float (read inside each shape, so a throwing read is that shape's answer)
     * @return array<string, array<string, mixed>>
     */
    private function shapes(\Closure $get): array
    {
        return [
            'json' => $this->answer(fn () => ['v' => $get()]),
            'plain' => $this->answer(fn () => $get()),
            'string' => $this->answer(fn () => (string) $get()),
            'interpolated' => $this->answer(fn () => self::interpolated($get())),
            'concat' => $this->answer(fn () => 'v='.$get()),
            'encoded' => $this->answer(fn () => json_encode(['v' => $get()])),
            'blade_echo' => $this->answer(fn () => Blade::render('{{ $v }}', ['v' => $get()], true)),
            'blade_json' => $this->answer(fn () => Blade::render('@json($v)', ['v' => $get()], true)),
        ];
    }

    private static function interpolated(mixed $v): string
    {
        return "v={$v}";
    }

    /**
     * The response Laravel makes of what a controller returns.
     *
     * @return array<string, mixed>
     */
    private function answer(\Closure $make): array
    {
        try {
            $response = Router::toResponse(Request::create('/float', 'GET'), $make());
        } catch (\Throwable $e) {
            return ['thrown' => self::thrown($e)];
        }

        return [
            'status' => $response->getStatusCode(),
            'content_type' => $response->headers->get('Content-Type'),
            'body' => (string) $response->getContent(),
        ];
    }

    /**
     * A row of the table with this run's: equal, or differing only in cells, which are then kept per
     * PHP version ({php_<version>: cell}). Any other difference, or a cell this PHP version already
     * wrote differently (another Laravel major), throws.
     *
     * @param  array<string, mixed>  $kept
     * @param  array<string, mixed>  $row
     * @param  list<string>  $earlier  the PHP versions that wrote the table, none if this one is among them
     * @return array<string, mixed>
     */
    private static function merged(array $kept, array $row, string $php, array $earlier, string $run): array
    {
        $fail = fn () => new \LogicException(self::label($row).": $run differs from the table: ".json_encode([$kept, $row]));
        foreach ($row['cells'] as $name => $cell) {
            $was = $kept['cells'][$name] ?? null;
            if (self::byVersion($was)) {
                if (array_key_exists($php, $was) && $was[$php] !== $cell) {
                    throw $fail();
                }
                $was[$php] = $cell;
                ksort($was);
                $row['cells'][$name] = $was;
            } elseif ($was !== $cell) {
                if ($earlier === []) {
                    throw $fail();
                }
                $byVersion = array_fill_keys($earlier, $was);
                $byVersion[$php] = $cell;
                ksort($byVersion);
                $row['cells'][$name] = $byVersion;
            }
            $kept['cells'][$name] = $row['cells'][$name];
        }
        if ($kept !== $row) {
            throw $fail();
        }

        return $row;
    }

    /**
     * A row with each per-version cell resolved for this PHP version (null where the table has
     * none for it, which fails the check).
     *
     * @param  array<string, mixed>  $row
     * @return array<string, mixed>
     */
    private static function forVersion(array $row, string $php): array
    {
        foreach ($row['cells'] as $name => $cell) {
            if (self::byVersion($cell)) {
                $row['cells'][$name] = $cell[$php] ?? null;
            }
        }

        return $row;
    }

    private static function byVersion(mixed $cell): bool
    {
        return is_array($cell) && $cell !== [] && str_starts_with((string) array_key_first($cell), 'php_');
    }

    /**
     * @param  array<string, mixed>  $old
     * @param  array<string, list<array<string, mixed>>>  $sections
     */
    private static function sameLabels(array $old, array $sections): bool
    {
        foreach ($sections as $name => $rows) {
            if (array_map(fn (array $r) => self::label($r), $old[$name] ?? []) !== array_map(fn (array $r) => self::label($r), $rows)) {
                return false;
            }
        }

        return true;
    }

    /** @param  array<string, mixed>  $row */
    private static function label(array $row): string
    {
        return array_key_exists('column', $row) ? $row['column'].': '.json_encode($row['stored']) : (string) $row['value'];
    }

    private static function text(mixed $value): ?string
    {
        return match (true) {
            $value === null => null,
            is_float($value), is_bool($value) => var_export($value, true),
            default => (string) $value,
        };
    }

    /** @return array{class: string, message: string} the message without the connection details Laravel appends */
    private static function thrown(\Throwable $e): array
    {
        $message = $e->getMessage();
        $cut = strpos($message, ' (Connection: ');

        return ['class' => get_class($e), 'message' => $cut === false ? $message : substr($message, 0, $cut)];
    }

    private function withPostgres(): bool
    {
        return config('database.connections.'.self::PGSQL) !== null;
    }
}

class FloatAnswerRow extends Model
{
    protected $table = 'float_answers';

    protected $guarded = [];

    public $timestamps = false;

    protected function casts(): array
    {
        return array_filter(array_map(fn (array $c) => $c[1], FloatAnswersTest::COLUMNS));
    }
}
