<?php

namespace Tests\Feature;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Schema;
use Tests\TestCase;

/**
 * Eloquent's change check and stored text of date columns (php/tests/fixtures/date-changes.json),
 * from the installed Laravel itself.
 *
 * `creates`: a value given to `create()`, the text PHP stored, the timestamps it wrote, what a
 * fresh model reads back and serializes. `changes`: a row PHP wrote, read back fresh, then one
 * value given to `update([...])` or assigned and `save()`d: whether PHP wrote (the UPDATE
 * statements it ran), the column's stored text and `updated_at` before and after, and
 * `getChanges()`. The columns: three date casts (`datetime`, `date`, `immutable_datetime`), a
 * timestamp column without a date cast, and `created_at`, a date through the model's timestamps.
 * The values: a Carbon (a point in time and the zone it is in), text, null, and the value the
 * model read. Most cases run in UTC; a few run with the app's zone set to Europe/Berlin (a
 * Carbon in another zone, the autumn fold). The clock is frozen: CREATED for the row PHP
 * writes first, CHANGED for the change. Both runtimes' tests carry the rows (Rust: php.rs; Go:
 * php/php_test.go).
 *
 * COGNATE_DATE_CHANGES_WRITE=1 writes this Laravel major into the table instead of comparing (a
 * second major must give the same results, or the write fails naming the case).
 */
class DateChangesTest extends TestCase
{
    private const TABLE = __DIR__.'/../../../../../php/tests/fixtures/date-changes.json';

    private const CONNECTION = 'date_changes';

    private const CREATED = '2026-03-04 05:06:07.250000';

    private const CHANGED = '2026-03-04 06:07:08.750000';

    /** @var array<string, string|null> column => cast (null: none) */
    public const COLUMNS = [
        'c_datetime' => 'datetime',
        'c_date' => 'date',
        'c_immutable' => 'immutable_datetime',
        'c_plain' => null,
        'created_at' => null,
    ];

    private string $zone;

    protected function setUp(): void
    {
        parent::setUp();

        $this->zone = date_default_timezone_get();
        config(['database.connections.'.self::CONNECTION => ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => '']]);
        Schema::connection(self::CONNECTION)->create('date_rows', function (Blueprint $table) {
            $table->id();
            $table->dateTime('c_datetime')->nullable();
            $table->date('c_date')->nullable();
            $table->dateTime('c_immutable')->nullable();
            $table->timestamp('c_plain')->nullable();
            $table->timestamps();
        });
    }

    protected function tearDown(): void
    {
        Carbon::setTestNow();
        date_default_timezone_set($this->zone);

        parent::tearDown();
    }

    public function test_date_columns_change_and_are_stored_as_the_table_says(): void
    {
        $write = getenv('COGNATE_DATE_CHANGES_WRITE') === '1';
        $major = (string) (int) app()->version();
        $old = is_file(self::TABLE) ? json_decode((string) file_get_contents(self::TABLE), true) : null;

        $creates = [];
        foreach (self::createCases() as [$zone, $column, $label, $given]) {
            $creates[] = $this->created($zone, $column, $label, $given);
        }
        $changes = [];
        foreach (self::changeCases() as [$zone, $column, $label, $start, $given]) {
            foreach (['update', 'save'] as $op) {
                $changes[] = $this->changed($zone, $op, $column, $label, $start, $given);
            }
        }

        if ($write) {
            $produced = [];
            if ($old !== null && self::labels($old['creates']) === self::labels($creates) && self::labels($old['changes']) === self::labels($changes)) {
                foreach ([[$old['creates'], $creates], [$old['changes'], $changes]] as [$kept, $new]) {
                    foreach ($new as $i => $case) {
                        if ($kept[$i] !== $case) {
                            throw new \LogicException(self::labels([$case])[0].": Laravel $major differs from the table: ".json_encode([$kept[$i], $case]));
                        }
                    }
                }
                $produced = $old['produced'];
            }
            $produced['laravel_'.$major] = app()->version();
            ksort($produced);
            $table = [
                'format' => 'cognate.date-changes/1',
                'about' => 'Eloquent\'s change check and stored text of date columns, as the installed Laravel decides them (SQLite, which keeps the text it is given). `creates` = a value given to `create()`: the text PHP stored (`stored`), the `created_at`/`updated_at` it wrote, what a fresh model reads (`read_kind` = get_debug_type, `read` = a date as `Y-m-d\\TH:i:s.uP`) and serializes (`array` = toArray()[column]). `changes` = a row `create()` wrote with `start`, read back fresh, then `given` passed to `update([column => given])` (`op` update) or assigned and saved (`op` save, `dirty` = isDirty(column) after the assignment): `writes` = the UPDATE statements PHP ran, `stored_before`/`stored` = the column\'s text before and after, `updated_at_before`/`updated_at` the same for updated_at, `changes` = getChanges()\'s keys. A value: `carbon` = Carbon::parse(value)->setTimezone(zone), `text` = the text itself, `null`, `read` = the attribute the fresh model read. `zone` = the app\'s zone (config app.timezone and date_default_timezone_set) for the case. The clock is frozen at `created` (in the case\'s zone) for the first write and at `changed` for the change. Written and checked by examples/medialibrary/php/tests/Feature/DateChangesTest.php; the Rust runtime (php.rs) and the Go runtime (php/php_test.go) carry the rows.',
                'produced' => $produced,
                'created' => self::CREATED,
                'changed' => self::CHANGED,
                'columns' => self::COLUMNS,
                'creates' => $creates,
                'changes' => $changes,
            ];
            file_put_contents(self::TABLE, json_encode($table, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE)."\n");
            $this->markTestSkipped('wrote the Laravel '.$major.' results to '.realpath(self::TABLE));
        }

        $this->assertNotNull($old, 'no table: write it first');
        $this->assertSame(self::COLUMNS, $old['columns']);
        $this->assertSame([self::CREATED, self::CHANGED], [$old['created'], $old['changed']]);
        $this->assertSame($old['creates'], $creates);
        $this->assertSame($old['changes'], $changes);
    }

    /**
     * The values given to `create()`: [zone, column, label, value].
     *
     * @return list<array{string, string, string, array<string, string>}>
     */
    private static function createCases(): array
    {
        $cases = [];
        foreach (array_keys(self::COLUMNS) as $column) {
            $cases[] = ['UTC', $column, 'a whole second', self::carbon('2026-01-02T03:04:05.000000+00:00')];
            $cases[] = ['UTC', $column, 'half a second', self::carbon('2026-01-02T03:04:05.500000+00:00')];
            $cases[] = ['UTC', $column, '999999 microseconds', self::carbon('2026-01-02T03:04:05.999999+00:00')];
            $cases[] = ['UTC', $column, 'Y-m-d H:i:s text', self::text('2026-01-02 03:04:05')];
            $cases[] = ['UTC', $column, 'ISO 8601 text with a fraction and Z', self::text('2026-01-02T03:04:05.999999Z')];
            $cases[] = ['UTC', $column, 'Y-m-d text', self::text('2026-01-02')];
            $cases[] = ['UTC', $column, 'null', ['kind' => 'null']];
        }
        $berlin = 'Europe/Berlin';
        $cases[] = [$berlin, 'c_datetime', 'a Carbon in the app\'s zone, half a second', self::carbon('2026-01-02T02:04:05.500000+00:00', $berlin)];
        $cases[] = [$berlin, 'c_datetime', 'a Carbon in UTC, the same point in time', self::carbon('2026-01-02T02:04:05.500000+00:00')];
        $cases[] = [$berlin, 'c_datetime', 'ISO 8601 text with Z', self::text('2026-01-02T03:04:05.500000Z')];
        $cases[] = [$berlin, 'c_datetime', 'ISO 8601 text with an offset', self::text('2026-01-02T03:04:05+05:00')];
        $cases[] = [$berlin, 'c_plain', 'a Carbon in the app\'s zone, half a second', self::carbon('2026-01-02T02:04:05.500000+00:00', $berlin)];
        $cases[] = [$berlin, 'c_plain', 'a Carbon in UTC, the same point in time', self::carbon('2026-01-02T02:04:05.500000+00:00')];

        return $cases;
    }

    /**
     * The changes: [zone, column, label, the value the row is created with, the value given].
     *
     * @return list<array{string, string, string, array<string, string>, array<string, string>}>
     */
    private static function changeCases(): array
    {
        $value = self::carbon('2026-01-02T03:04:05.000000+00:00');
        $midnight = self::carbon('2026-01-02T00:00:00.000000+00:00');
        $null = ['kind' => 'null'];
        $cases = [];
        foreach (array_keys(self::COLUMNS) as $column) {
            $cases[] = ['UTC', $column, 'the same value', $value, $value];
            $cases[] = ['UTC', $column, 'the same second, half a second later', $value, self::carbon('2026-01-02T03:04:05.500000+00:00')];
            $cases[] = ['UTC', $column, 'the same second, 999999 microseconds later', $value, self::carbon('2026-01-02T03:04:05.999999+00:00')];
            $cases[] = ['UTC', $column, 'the next second', $value, self::carbon('2026-01-02T03:04:06.000000+00:00')];
            $cases[] = ['UTC', $column, 'the second before', $value, self::carbon('2026-01-02T03:04:04.999999+00:00')];
            $cases[] = ['UTC', $column, 'null to a value', $null, $value];
            $cases[] = ['UTC', $column, 'a value to null', $value, $null];
            $cases[] = ['UTC', $column, 'null to null', $null, $null];
            $cases[] = ['UTC', $column, 'the same value as Y-m-d H:i:s text', $value, self::text('2026-01-02 03:04:05')];
            $cases[] = ['UTC', $column, 'the same second as ISO 8601 text', $value, self::text('2026-01-02T03:04:05.500000Z')];
            $cases[] = ['UTC', $column, 'midnight as Y-m-d text', $midnight, self::text('2026-01-02')];
            $cases[] = ['UTC', $column, 'the value the model read', $value, ['kind' => 'read']];
        }
        $berlin = 'Europe/Berlin';
        $cases[] = [$berlin, 'c_datetime', 'the same wall time on both sides of the autumn fold', self::carbon('2026-10-25T00:30:00.000000+00:00', $berlin), self::carbon('2026-10-25T01:30:00.000000+00:00', $berlin)];
        $cases[] = [$berlin, 'c_datetime', 'the same point in time as a Carbon in UTC', self::carbon('2026-01-02T02:04:05.000000+00:00', $berlin), self::carbon('2026-01-02T02:04:05.000000+00:00')];
        $cases[] = [$berlin, 'c_datetime', 'the same second in the app\'s zone, half a second later', self::carbon('2026-01-02T02:04:05.000000+00:00', $berlin), self::carbon('2026-01-02T02:04:05.500000+00:00', $berlin)];

        return $cases;
    }

    /** @return array<string, mixed> */
    private function created(string $zone, string $column, string $label, array $given): array
    {
        return $this->inZone($zone, function () use ($zone, $column, $label, $given) {
            Carbon::setTestNow(Carbon::parse(self::CREATED));
            $case = [
                'zone' => $zone,
                'column' => $column,
                'cast' => self::COLUMNS[$column],
                'label' => $label,
                'given' => $given,
                'thrown' => null,
                'stored' => null,
                'created_at' => null,
                'updated_at' => null,
                'read_kind' => null,
                'read' => null,
                'array' => null,
            ];
            try {
                $row = DateRow::create([$column => self::value($given, $column, null)]);
            } catch (\Throwable $e) {
                $case['thrown'] = ['class' => get_class($e), 'message' => $e->getMessage()];

                return $case;
            }
            $raw = self::raw($row->id);
            $case['stored'] = $raw[$column];
            $case['created_at'] = $raw['created_at'];
            $case['updated_at'] = $raw['updated_at'];
            $fresh = DateRow::query()->findOrFail($row->id);
            $value = $fresh->{$column};
            $case['read_kind'] = get_debug_type($value);
            $case['read'] = self::shown($value);
            $case['array'] = $fresh->toArray()[$column];

            return $case;
        });
    }

    /** @return array<string, mixed> */
    private function changed(string $zone, string $op, string $column, string $label, array $start, array $given): array
    {
        return $this->inZone($zone, function () use ($zone, $op, $column, $label, $start, $given) {
            Carbon::setTestNow(Carbon::parse(self::CREATED));
            $id = DateRow::create([$column => self::value($start, $column, null)])->id;
            $before = self::raw($id);
            Carbon::setTestNow(Carbon::parse(self::CHANGED));
            $row = DateRow::query()->findOrFail($id);
            $value = self::value($given, $column, $row);
            $db = DB::connection(self::CONNECTION);
            $db->enableQueryLog();
            $db->flushQueryLog();
            $dirty = null;
            $thrown = null;
            try {
                if ($op === 'update') {
                    $row->update([$column => $value]);
                } else {
                    $row->{$column} = $value;
                    $dirty = $row->isDirty($column);
                    $row->save();
                }
            } catch (\Throwable $e) {
                $thrown = ['class' => get_class($e), 'message' => $e->getMessage()];
            }
            $writes = count(array_filter($db->getQueryLog(), fn (array $q) => str_starts_with(strtolower(ltrim($q['query'])), 'update')));
            $db->disableQueryLog();
            $after = self::raw($id);

            return [
                'zone' => $zone,
                'op' => $op,
                'column' => $column,
                'cast' => self::COLUMNS[$column],
                'label' => $label,
                'start' => $start,
                'given' => $given,
                'thrown' => $thrown,
                'dirty' => $dirty,
                'writes' => $writes,
                'stored_before' => $before[$column],
                'stored' => $after[$column],
                'updated_at_before' => $before['updated_at'],
                'updated_at' => $after['updated_at'],
                'changes' => array_keys($row->getChanges()),
            ];
        });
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
    private static function value(array $given, string $column, ?Model $row): mixed
    {
        return match ($given['kind']) {
            'carbon' => Carbon::parse($given['value'])->setTimezone($given['zone']),
            'text' => $given['value'],
            'null' => null,
            'read' => $row?->{$column},
        };
    }

    private static function shown(mixed $value): mixed
    {
        return $value instanceof \DateTimeInterface ? $value->format('Y-m-d\TH:i:s.uP') : $value;
    }

    /** @return array<string, mixed> */
    private static function raw(int $id): array
    {
        return (array) DB::connection(self::CONNECTION)->table('date_rows')->where('id', $id)->first();
    }

    /**
     * @param  list<array<string, mixed>>  $cases
     * @return list<string>
     */
    private static function labels(array $cases): array
    {
        return array_map(fn (array $c) => $c['zone'].' '.($c['op'] ?? 'create').' '.$c['column'].': '.$c['label'], $cases);
    }
}

class DateRow extends Model
{
    protected $connection = 'date_changes';

    protected $table = 'date_rows';

    protected $guarded = [];

    protected function casts(): array
    {
        return array_filter(DateChangesTest::COLUMNS);
    }
}
