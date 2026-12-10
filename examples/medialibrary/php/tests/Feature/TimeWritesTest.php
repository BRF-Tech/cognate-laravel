<?php

namespace Tests\Feature;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Schema;
use Tests\TestCase;

/**
 * The time text Eloquent stores and reads back in an app zone, on SQLite and PostgreSQL
 * (php/tests/fixtures/time-writes.json), from the installed Laravel itself.
 *
 * `nows`: the clock frozen at a point in time in the app's zone, then `create()` (the
 * timestamps), `update([c_cast => now()])`, `update([c_plain => now()])` or `touch()`: the text
 * each column holds, and what a fresh model reads and serializes. The points: a regular time in
 * UTC, Europe/Berlin (winter and summer), Europe/Istanbul and America/New_York, both sides of
 * Berlin's autumn fold, the seconds around its spring gap, and fractions before 1970.
 * `creates`: a value given to `create()` (a Carbon in a zone, or text) for a datetime-cast column
 * (`c_cast`) or a timestamp column without a cast (`c_plain`): the stored text, what a fresh
 * model reads and serializes, and the JSON of the model `create()` returned. SQLite keeps the
 * text it is given; a PostgreSQL `timestamp(0)` column parses it. Text into either column
 * includes wall times Berlin's and New York's spring gap skips or autumn fold repeats.
 * `c_tz` is a datetime-cast `timestampTz` column (PostgreSQL `timestamp(0) with time zone`; on SQLite
 * the same text column as the others).
 * `reads`: text written by the query builder (no model, so no cast) to `c_cast`, `created_at` and `c_tz`,
 * then read by a model in an app zone: wall times a DST gap skips or a fold repeats, a fraction,
 * and ISO 8601 text with an offset.
 *
 * COGNATE_TIME_WRITES_WRITE=1 writes this Laravel major and PHP version into the table instead of
 * comparing (a second major or PHP version must give the same results, or the write fails naming
 * the case). The PostgreSQL
 * rows need a database (COGNATE_TIME_WRITES_PG_HOST, _PORT, _DATABASE, _USERNAME, _PASSWORD):
 * writing requires it; a check without it compares the SQLite rows only.
 */
class TimeWritesTest extends TestCase
{
    private const TABLE = __DIR__.'/../../../../../php/tests/fixtures/time-writes.json';

    private const SQLITE = 'time_writes';

    private const PGSQL = 'time_writes_pg';

    /** When a row is created before the change a `nows` case makes. */
    private const CREATED = '2026-01-02T03:04:05.000000+00:00';

    /** @var array<string, string|null> column => cast (null: none) */
    public const COLUMNS = [
        'c_cast' => 'datetime',
        'c_plain' => null,
        'c_tz' => 'datetime',
        'created_at' => null,
        'updated_at' => null,
    ];

    private string $zone;

    protected function setUp(): void
    {
        parent::setUp();

        $this->zone = date_default_timezone_get();
        config(['database.connections.'.self::SQLITE => ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => '']]);
        $host = getenv('COGNATE_TIME_WRITES_PG_HOST');
        if (is_string($host) && $host !== '') {
            config(['database.connections.'.self::PGSQL => [
                'driver' => 'pgsql',
                'host' => $host,
                'port' => (string) getenv('COGNATE_TIME_WRITES_PG_PORT'),
                'database' => (string) getenv('COGNATE_TIME_WRITES_PG_DATABASE'),
                'username' => (string) getenv('COGNATE_TIME_WRITES_PG_USERNAME'),
                'password' => (string) getenv('COGNATE_TIME_WRITES_PG_PASSWORD'),
                'charset' => 'utf8',
                'prefix' => '',
                'search_path' => 'public',
                'sslmode' => 'disable',
            ]]);
        }
        foreach ($this->drivers() as $connection) {
            Schema::connection($connection)->dropIfExists('time_rows');
            Schema::connection($connection)->create('time_rows', function (Blueprint $table) {
                $table->id();
                $table->string('label')->nullable();
                $table->dateTime('c_cast')->nullable();
                $table->timestamp('c_plain')->nullable();
                $table->timestampTz('c_tz')->nullable();
                $table->timestamps();
            });
        }
    }

    protected function tearDown(): void
    {
        foreach ($this->drivers() as $connection) {
            Schema::connection($connection)->dropIfExists('time_rows');
        }
        Carbon::setTestNow();
        date_default_timezone_set($this->zone);

        parent::tearDown();
    }

    public function test_time_columns_are_stored_and_read_as_the_table_says(): void
    {
        $write = getenv('COGNATE_TIME_WRITES_WRITE') === '1';
        $major = (string) (int) app()->version();
        $old = is_file(self::TABLE) ? json_decode((string) file_get_contents(self::TABLE), true) : null;
        $drivers = $this->drivers();
        if ($write) {
            $this->assertSame([self::SQLITE, self::PGSQL], $drivers, 'writing the table needs the PostgreSQL rows too: set COGNATE_TIME_WRITES_PG_*');
        }

        $nows = [];
        $creates = [];
        $reads = [];
        foreach ($drivers as $connection) {
            foreach (self::nowCases() as [$zone, $label, $at]) {
                foreach (['create', 'update c_cast', 'update c_plain', 'update c_tz', 'touch'] as $op) {
                    $nows[] = $this->nowCase($connection, $zone, $label, $at, $op);
                }
            }
            foreach (self::createCases() as [$zone, $column, $label, $given]) {
                $creates[] = $this->created($connection, $zone, $column, $label, $given);
            }
            foreach (self::readCases() as [$zone, $label, $text]) {
                $reads[] = $this->readCase($connection, $zone, $label, $text);
            }
        }

        if ($write) {
            $produced = [];
            if ($old !== null && self::labels($old['nows']) === self::labels($nows) && self::labels($old['creates']) === self::labels($creates)
                && self::labels($old['reads'] ?? []) === self::labels($reads)) {
                foreach ([[$old['nows'], $nows], [$old['creates'], $creates], [$old['reads'], $reads]] as [$kept, $new]) {
                    foreach ($new as $i => $case) {
                        if ($kept[$i] !== $case) {
                            throw new \LogicException(self::labels([$case])[0].": Laravel $major differs from the table: ".json_encode([$kept[$i], $case]));
                        }
                    }
                }
                $produced = $old['produced'];
            }
            $produced['laravel_'.$major] = app()->version();
            $produced['php_'.PHP_MAJOR_VERSION.'.'.PHP_MINOR_VERSION] = PHP_VERSION;
            ksort($produced);
            $table = [
                'format' => 'cognate.time-writes/1',
                'about' => 'The time text Eloquent stores and reads back in an app zone, as the installed Laravel does it, on SQLite (which keeps the text it is given) and PostgreSQL (`timestamp(0) without time zone` columns and c_tz `timestamp(0) with time zone`, which parse it; the session zone UTC). `driver` = sqlite or pgsql; `zone` = the app zone (config app.timezone and date_default_timezone_set). `nows` = the clock frozen at `at` (a point in time, set in the app zone as now() is), then `op`: `create` (create() with a label: the timestamps), `update c_cast` (update([c_cast => now()]) on a row created at `created` in the same zone), `update c_plain` (the same on the column without a cast), `update c_tz` (the same on the timestampTz column) or `touch`; `stored` = the columns\' text after the op, `read` = what a fresh model reads (a date as `Y-m-d\\TH:i:s.uP`, text as it is), `array` = toArray(). `creates` = `given` passed to create([column => given]): a Carbon (`carbon` = Carbon::parse(value)->setTimezone(zone)) or text; `stored`, `read_kind` (get_debug_type), `read`, `array` as above, `created_json` = the column in the JSON of the model create() returned (what a create route answers), or `thrown` (class and message, the message up to its connection details). `reads` = `text` inserted by the query builder (no cast) into c_cast, created_at and c_tz, then a fresh model read in the app zone: `stored`, `read_kind`, `read`, `array` per column, or `thrown`. `columns` = each column\'s cast. `produced` = the Laravel majors and PHP versions that wrote the table: each wrote the same rows. Written and checked by examples/medialibrary/php/tests/Feature/TimeWritesTest.php.',
                'produced' => $produced,
                'created' => self::CREATED,
                'columns' => self::COLUMNS,
                'nows' => $nows,
                'creates' => $creates,
                'reads' => $reads,
            ];
            file_put_contents(self::TABLE, json_encode($table, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE)."\n");
            $this->markTestSkipped('wrote the Laravel '.$major.' results to '.realpath(self::TABLE));
        }

        $this->assertNotNull($old, 'no table: write it first');
        $this->assertSame(self::COLUMNS, $old['columns']);
        $this->assertSame(self::CREATED, $old['created']);
        $kept = fn (array $cases) => array_values(array_filter($cases, fn (array $c) => in_array($c['driver'] === 'pgsql' ? self::PGSQL : self::SQLITE, $drivers, true)));
        $this->assertSame($kept($old['nows']), $nows);
        $this->assertSame($kept($old['creates']), $creates);
        $this->assertSame($kept($old['reads']), $reads);
    }

    /**
     * The clock's points: [zone, label, the point in time].
     *
     * @return list<array{string, string, string}>
     */
    private static function nowCases(): array
    {
        return [
            ['UTC', 'a regular time', '2026-03-04T05:06:07.250000+00:00'],
            ['Europe/Berlin', 'winter time', '2026-03-04T05:06:07.250000+00:00'],
            ['Europe/Berlin', 'summer time', '2026-07-04T05:06:07.250000+00:00'],
            ['Europe/Istanbul', 'a fixed offset', '2026-03-04T05:06:07.250000+00:00'],
            ['America/New_York', 'a negative offset on the day before UTC', '2026-03-04T03:06:07.250000+00:00'],
            ['Europe/Berlin', 'the first 02:30 of the autumn fold', '2026-10-25T00:30:00.250000+00:00'],
            ['Europe/Berlin', 'the second 02:30 of the autumn fold', '2026-10-25T01:30:00.250000+00:00'],
            ['Europe/Berlin', 'the last second before the spring gap', '2026-03-29T00:59:59.750000+00:00'],
            ['Europe/Berlin', 'the first second after the spring gap', '2026-03-29T01:00:00.250000+00:00'],
            ['UTC', 'half a second before 1970', '1969-12-31T23:59:59.500000+00:00'],
            ['Europe/Berlin', 'half a second before 1970 in the app zone', '1969-12-31T22:59:59.500000+00:00'],
            ['UTC', 'a fraction in 1960', '1960-06-15T12:00:00.250000+00:00'],
        ];
    }

    /**
     * The values given to `create()`: [zone, column, label, value].
     *
     * @return list<array{string, string, string, array<string, string>}>
     */
    private static function createCases(): array
    {
        $cases = [];
        foreach (['c_cast', 'c_plain', 'c_tz'] as $column) {
            $cases[] = ['UTC', $column, 'half a second before 1970', self::carbon('1969-12-31T23:59:59.500000+00:00')];
            $cases[] = ['UTC', $column, 'a microsecond before 1970', self::carbon('1969-12-31T23:59:59.999999+00:00')];
            $cases[] = ['UTC', $column, 'a fraction in 1960', self::carbon('1960-06-15T12:00:00.250000+00:00')];
            $cases[] = ['Europe/Berlin', $column, 'a Carbon in the app zone', self::carbon('2026-01-02T02:04:05.250000+00:00', 'Europe/Berlin')];
            $cases[] = ['Europe/Berlin', $column, 'a Carbon in UTC', self::carbon('2026-01-02T02:04:05.250000+00:00')];
            $cases[] = ['Europe/Berlin', $column, 'a Carbon in Europe/Istanbul', self::carbon('2026-01-02T02:04:05.250000+00:00', 'Europe/Istanbul')];
        }
        foreach ([
            'Y-m-d H:i:s' => '2026-01-02 03:04:05',
            'Y-m-d H:i:s with a fraction' => '2026-01-02 03:04:05.5',
            'ISO 8601 with a fraction and Z' => '2026-01-02T03:04:05.999999Z',
            'ISO 8601 with an offset' => '2026-01-02T03:04:05+05:00',
            'ISO 8601 without a zone' => '2026-01-02T03:04:05',
            'Y-m-d H:i' => '2026-01-02 03:04',
            'Y-m-d' => '2026-01-02',
            'empty text' => '',
            'text that is no date' => 'not a date',
        ] as $label => $text) {
            $cases[] = ['UTC', 'c_plain', $label.' text', self::text($text)];
        }
        $cases[] = ['Europe/Berlin', 'c_plain', 'ISO 8601 with Z text', self::text('2026-01-02T03:04:05.500000Z')];
        $cases[] = ['UTC', 'c_plain', 'February 30 text', self::text('2026-02-30 03:04:05')];
        $cases[] = ['Europe/Berlin', 'c_plain', 'Y-m-d H:i:s text', self::text('2026-01-02 03:04:05')];
        $cases[] = ['Europe/Berlin', 'c_plain', 'a wall time the spring gap skips', self::text('2026-03-29 02:30:00')];
        $cases[] = ['Europe/Berlin', 'c_plain', 'a wall time the autumn fold repeats', self::text('2026-10-25 02:30:00')];
        $cases[] = ['America/New_York', 'c_plain', 'a wall time the spring gap skips', self::text('2026-03-08 02:30:00')];
        $cases[] = ['America/New_York', 'c_plain', 'a wall time the autumn fold repeats', self::text('2026-11-01 01:30:00')];
        $cases[] = ['Europe/Berlin', 'c_cast', 'Y-m-d H:i:s text', self::text('2026-01-02 03:04:05')];
        $cases[] = ['Europe/Berlin', 'c_cast', 'a wall time the spring gap skips', self::text('2026-03-29 02:30:00')];
        $cases[] = ['Europe/Berlin', 'c_cast', 'a wall time the autumn fold repeats', self::text('2026-10-25 02:30:00')];
        $cases[] = ['America/New_York', 'c_cast', 'a wall time the spring gap skips', self::text('2026-03-08 02:30:00')];
        $cases[] = ['America/New_York', 'c_cast', 'a wall time the autumn fold repeats', self::text('2026-11-01 01:30:00')];
        $cases[] = ['UTC', 'c_tz', 'Y-m-d H:i:s text', self::text('2026-01-02 03:04:05')];
        $cases[] = ['Europe/Berlin', 'c_tz', 'Y-m-d H:i:s text', self::text('2026-01-02 03:04:05')];
        $cases[] = ['Europe/Berlin', 'c_tz', 'a wall time the spring gap skips', self::text('2026-03-29 02:30:00')];
        $cases[] = ['Europe/Berlin', 'c_tz', 'a wall time the autumn fold repeats', self::text('2026-10-25 02:30:00')];

        return $cases;
    }

    /**
     * The text written without a model: [zone, label, text].
     *
     * @return list<array{string, string, string}>
     */
    private static function readCases(): array
    {
        return [
            ['UTC', 'Y-m-d H:i:s before 1970', '1969-12-31 23:59:59'],
            ['Europe/Berlin', 'a wall time the spring gap skips', '2026-03-29 02:30:00'],
            ['Europe/Berlin', 'a wall time the autumn fold repeats', '2026-10-25 02:30:00'],
            ['America/New_York', 'a wall time the spring gap skips', '2026-03-08 02:30:00'],
            ['America/New_York', 'a wall time the autumn fold repeats', '2026-11-01 01:30:00'],
            ['Europe/Berlin', 'Y-m-d H:i:s with a fraction', '2026-01-02 03:04:05.5'],
            ['Europe/Berlin', 'ISO 8601 with +00:00', '2026-01-02T03:04:05+00:00'],
            ['Europe/Berlin', 'ISO 8601 with a fraction and +00:00', '2026-01-02T03:04:05.250000+00:00'],
            ['Europe/Berlin', 'Y-m-d', '2026-01-02'],
        ];
    }

    /** @return array<string, mixed> */
    private function readCase(string $connection, string $zone, string $label, string $text): array
    {
        return $this->inZone($zone, function () use ($connection, $zone, $label, $text) {
            $case = [
                'driver' => $this->driverName($connection),
                'zone' => $zone,
                'label' => $label,
                'text' => $text,
                'thrown' => null,
                'stored' => null,
                'read_kind' => null,
                'read' => null,
                'array' => null,
            ];
            try {
                $id = DB::connection($connection)->table('time_rows')->insertGetId(['label' => 'read', 'c_cast' => $text, 'created_at' => $text, 'c_tz' => $text]);
                $fresh = TimeRow::on($connection)->findOrFail($id);
                $array = $fresh->toArray();
                $raw = $this->raw($connection, $id);
                foreach (['c_cast', 'created_at', 'c_tz'] as $column) {
                    $case['stored'][$column] = $raw[$column];
                    $case['read_kind'][$column] = get_debug_type($fresh->{$column});
                    $case['read'][$column] = self::shown($fresh->{$column});
                    $case['array'][$column] = $array[$column];
                }
            } catch (\Throwable $e) {
                $case['thrown'] = self::thrown($e);
            }

            return $case;
        });
    }

    /** @return array<string, mixed> */
    private function nowCase(string $connection, string $zone, string $label, string $at, string $op): array
    {
        return $this->inZone($zone, function () use ($connection, $zone, $label, $at, $op) {
            $case = [
                'driver' => $this->driverName($connection),
                'zone' => $zone,
                'label' => $label,
                'at' => $at,
                'op' => $op,
                'thrown' => null,
                'stored' => null,
                'read' => null,
                'array' => null,
            ];
            try {
                if ($op === 'create') {
                    Carbon::setTestNow(Carbon::parse($at)->setTimezone($zone));
                    $row = TimeRow::on($connection)->create(['label' => 'now']);
                } else {
                    Carbon::setTestNow(Carbon::parse(self::CREATED)->setTimezone($zone));
                    $row = TimeRow::on($connection)->create(['label' => 'now']);
                    Carbon::setTestNow(Carbon::parse($at)->setTimezone($zone));
                    $row = TimeRow::on($connection)->findOrFail($row->id);
                    match ($op) {
                        'update c_cast' => $row->update(['c_cast' => now()]),
                        'update c_plain' => $row->update(['c_plain' => now()]),
                        'update c_tz' => $row->update(['c_tz' => now()]),
                        'touch' => $row->touch(),
                    };
                }
            } catch (\Throwable $e) {
                $case['thrown'] = self::thrown($e);

                return $case;
            }
            $raw = $this->raw($connection, $row->id);
            $fresh = TimeRow::on($connection)->findOrFail($row->id);
            $array = $fresh->toArray();
            foreach (array_keys(self::COLUMNS) as $column) {
                $case['stored'][$column] = $raw[$column];
                $case['read'][$column] = self::shown($fresh->{$column});
                $case['array'][$column] = $array[$column];
            }

            return $case;
        });
    }

    /** @return array<string, mixed> */
    private function created(string $connection, string $zone, string $column, string $label, array $given): array
    {
        return $this->inZone($zone, function () use ($connection, $zone, $column, $label, $given) {
            Carbon::setTestNow(Carbon::parse(self::CREATED)->setTimezone($zone));
            $case = [
                'driver' => $this->driverName($connection),
                'zone' => $zone,
                'column' => $column,
                'cast' => self::COLUMNS[$column],
                'label' => $label,
                'given' => $given,
                'thrown' => null,
                'stored' => null,
                'read_kind' => null,
                'read' => null,
                'array' => null,
                'created_json' => null,
            ];
            try {
                $row = TimeRow::on($connection)->create([$column => self::value($given)]);
            } catch (\Throwable $e) {
                $case['thrown'] = self::thrown($e);

                return $case;
            }
            $case['created_json'] = json_decode($row->toJson(), true)[$column] ?? null;
            $case['stored'] = $this->raw($connection, $row->id)[$column];
            $fresh = TimeRow::on($connection)->findOrFail($row->id);
            $value = $fresh->{$column};
            $case['read_kind'] = get_debug_type($value);
            $case['read'] = self::shown($value);
            $case['array'] = $fresh->toArray()[$column];

            return $case;
        });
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

    /**
     * Runs a case with the app's zone set to `$zone` (Laravel sets PHP's default zone from
     * config('app.timezone') at boot), then puts the zone back.
     */
    private function inZone(string $zone, \Closure $run): mixed
    {
        $was = date_default_timezone_get();
        config(['app.timezone' => $zone]);
        date_default_timezone_set($zone);
        try {
            return $run();
        } finally {
            Carbon::setTestNow();
            date_default_timezone_set($was);
            config(['app.timezone' => $was]);
        }
    }

    /** @return array<string, string> */
    private static function carbon(string $at, string $zone = 'UTC'): array
    {
        return ['kind' => 'carbon', 'value' => $at, 'zone' => $zone];
    }

    /** @return array<string, string> */
    private static function text(string $text): array
    {
        return ['kind' => 'text', 'value' => $text];
    }

    /** @param  array<string, string>  $given */
    private static function value(array $given): mixed
    {
        return match ($given['kind']) {
            'carbon' => Carbon::parse($given['value'])->setTimezone($given['zone']),
            'text' => $given['value'],
        };
    }

    /** @return array{class: string, message: string} the message without the connection details Laravel appends */
    private static function thrown(\Throwable $e): array
    {
        $message = $e->getMessage();
        $cut = strpos($message, ' (Connection: ');

        return ['class' => get_class($e), 'message' => $cut === false ? $message : substr($message, 0, $cut)];
    }

    private static function shown(mixed $value): mixed
    {
        return $value instanceof \DateTimeInterface ? $value->format('Y-m-d\TH:i:s.uP') : $value;
    }

    /** @return array<string, mixed> */
    private function raw(string $connection, int $id): array
    {
        return (array) DB::connection($connection)->table('time_rows')->where('id', $id)->first();
    }

    /**
     * @param  list<array<string, mixed>>  $cases
     * @return list<string>
     */
    private static function labels(array $cases): array
    {
        return array_map(fn (array $c) => $c['driver'].' '.$c['zone'].' '.($c['op'] ?? (isset($c['column']) ? 'create '.$c['column'] : 'read')).': '.$c['label'], $cases);
    }
}

class TimeRow extends Model
{
    protected $table = 'time_rows';

    protected $guarded = [];

    protected function casts(): array
    {
        return array_filter(TimeWritesTest::COLUMNS);
    }
}
