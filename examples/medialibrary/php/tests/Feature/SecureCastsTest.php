<?php

namespace Tests\Feature;

use Illuminate\Database\Eloquent\Casts\ArrayObject;
use Illuminate\Database\Eloquent\Casts\AsEncryptedArrayObject;
use Illuminate\Database\Eloquent\Casts\AsEncryptedCollection;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Encryption\Encrypter;
use Illuminate\Support\Facades\Crypt;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Hash;
use Illuminate\Support\Facades\Schema;
use Tests\TestCase;

/**
 * The casts whose write Eloquent transforms for security (php/tests/fixtures/secure-casts.json):
 * `encrypted`, `encrypted:array`, `encrypted:json`, `encrypted:collection`, `encrypted:object`,
 * AsEncryptedArrayObject, AsEncryptedCollection and `hashed`, from the installed Laravel itself.
 *
 * Each case writes one value through the model (`create()`) into a text column, then records
 * the row PHP wrote (the column's raw text), the plaintext inside it (`Crypt::decryptString`),
 * what a fresh model reads back and serializes (`toArray()`), and whether assigning the same
 * value again makes the attribute dirty. A second list stores texts PHP didn't write through the
 * cast (a payload made with another key, a plaintext, a payload whose plaintext isn't JSON) and
 * records what each cast reads from them. Payloads and hashes are random (a fresh IV, a fresh
 * salt), so a check compares everything else, and re-reads the table's own rows: the rows one
 * Laravel major wrote read back the same on the other. Both runtimes' tests carry the rows
 * (Rust: php.rs; Go: php/php_test.go).
 *
 * The app key is the example's public TEST-ONLY key (phpunit.xml); the other key below is a
 * public TEST-ONLY key too. BCRYPT_ROUNDS is 4 (phpunit.xml).
 *
 * COGNATE_SECURE_CASTS_WRITE=1 writes this Laravel major's results into the table instead of
 * comparing (the results both majors share must be equal to what the table holds).
 */
class SecureCastsTest extends TestCase
{
    private const TABLE = __DIR__.'/../../../../../php/tests/fixtures/secure-casts.json';

    private const CONNECTION = 'secure_casts';

    /** 32 bytes of 0x01: a public TEST-ONLY key, not the app's. */
    private const OTHER_KEY = 'AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=';

    /** @var array<string, string> column => cast */
    public const CASTS = [
        'c_encrypted' => 'encrypted',
        'c_enc_array' => 'encrypted:array',
        'c_enc_json' => 'encrypted:json',
        'c_enc_collection' => 'encrypted:collection',
        'c_enc_object' => 'encrypted:object',
        'c_array_object' => AsEncryptedArrayObject::class,
        'c_collection' => AsEncryptedCollection::class,
        'c_hashed' => 'hashed',
    ];

    protected function setUp(): void
    {
        parent::setUp();

        config(['database.connections.'.self::CONNECTION => ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => '']]);
        Schema::connection(self::CONNECTION)->create('secure_rows', function (Blueprint $table) {
            $table->id();
            foreach (array_keys(self::CASTS) as $column) {
                $table->text($column)->nullable();
            }
        });
    }

    public function test_each_cast_writes_and_reads_as_the_table_says(): void
    {
        $write = getenv('COGNATE_SECURE_CASTS_WRITE') === '1';
        $major = (string) (int) app()->version();
        $old = is_file(self::TABLE) ? json_decode((string) file_get_contents(self::TABLE), true) : null;
        $oldWrites = self::byLabel($old['writes'] ?? []);
        $oldReads = self::byLabel($old['reads'] ?? []);

        $writes = [];
        foreach (self::writeCases($oldWrites) as [$column, $label, $given]) {
            $writes[] = self::written($column, $label, $given, $major);
        }
        $reads = [];
        foreach (self::readCases($oldReads) as [$column, $label, $stored]) {
            $reads[] = self::read($column, $label, $stored);
        }
        $paths = [];
        foreach (self::pathCases() as [$column, $label, $first, $path, $value]) {
            $paths[] = self::pathWritten($column, $label, $first, $path, $value);
        }

        if ($write) {
            $table = [
                'format' => 'cognate.secure-casts/1',
                'about' => 'The casts whose write Eloquent transforms for security, as the installed Laravel writes and reads them in a text column (SQLite): `writes` = a value given to `create()`: the raw text PHP stored (`raw`: the row), the plaintext inside it (`plain`, Crypt::decryptString; null for `hashed`), for `hashed` the stored hash\'s password_get_info() and Hash::check(given), what a fresh model reads (`read_kind` = get_debug_type, `read` = json_encode) and serializes (`array` = json_encode of toArray()[column]), or the exception (`thrown`); `dirty` per Laravel major: whether assigning the same value to a fresh model makes it dirty (originalIsEquivalent). `reads` = a text stored without the cast (`stored`: a payload made with another key, a plaintext, a payload whose plaintext isn\'t JSON) and what the cast reads from it. `paths` per Laravel major = an update() of `column->path` on a row the cast wrote: the raw text after it and whether it is still a payload. Payloads and hashes are random (fresh IV, fresh salt): a check compares the rest and re-reads `raw`/`stored` as they are. Written and checked by examples/medialibrary/php/tests/Feature/SecureCastsTest.php (app key and other key: public TEST-ONLY keys; BCRYPT_ROUNDS=4); the Rust runtime (php.rs) and the Go runtime (php/php_test.go) carry the same rows.',
                'produced' => self::produced($old, $major),
                'app_key' => (string) config('app.key'),
                'other_key' => 'base64:'.self::OTHER_KEY,
                'cipher' => (string) config('app.cipher'),
                'bcrypt_rounds' => (int) config('hashing.bcrypt.rounds'),
                'casts' => self::CASTS,
                'writes' => self::merge($old['writes'] ?? null, $writes, $major, 'dirty'),
                'reads' => self::merge($old['reads'] ?? null, $reads, $major, null),
                'paths' => self::merge($old['paths'] ?? null, $paths, $major, 'outcome'),
            ];
            file_put_contents(self::TABLE, json_encode($table, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE)."\n");
            $this->markTestSkipped('wrote the Laravel '.$major.' results to '.realpath(self::TABLE));
        }

        $this->assertNotNull($old, 'no table: write it first');
        $this->assertSame((string) config('app.key'), $old['app_key']);
        $this->assertSame(self::CASTS, $old['casts']);
        $this->assertSame(self::shared($old['writes'], 'dirty', $major), self::shared($writes, 'dirty', $major));
        $this->assertSame(self::shared($old['reads'], null, $major), self::shared($reads, null, $major));
        $this->assertSame(self::shared($old['paths'], 'outcome', $major), self::shared($paths, 'outcome', $major));

        // The table's own rows, as the major that wrote them stored them: this major reads
        // them the same.
        foreach ($old['writes'] as $case) {
            if ($case['raw'] === null) {
                continue;
            }
            $again = self::read($case['column'], $case['label'], $case['raw']);
            $this->assertSame(
                [$case['read_kind'], $case['read'], $case['array']],
                [$again['read_kind'], $again['read'], $again['array']],
                $case['label'],
            );
            if ($case['plain'] !== null) {
                $this->assertSame($case['plain'], Crypt::decryptString($case['raw']), $case['label']);
            }
            if ($case['hash'] !== null) {
                $this->assertSame($case['hash']['check'], Hash::check(json_decode($case['given']), $case['raw']), $case['label']);
            }
        }
    }

    /**
     * The values written per cast: [column, label, value]. A value that is random (a hash) comes
     * from the table when it has the case, so a check gives the cast the same value.
     *
     * @param  array<string, array<string, mixed>>  $old
     * @return list<array{string, string, mixed}>
     */
    private static function writeCases(array $old): array
    {
        $given = fn (string $label, callable $make) => isset($old[$label]) ? json_decode($old[$label]['given']) : $make();
        $cases = [];
        foreach (['text' => 'a secret note', 'empty text' => '', 'unicode and slashes' => 'çğü 東京 a/b €', 'integer' => 42, 'null' => null, 'array' => ['a' => 1]] as $label => $value) {
            $cases[] = ['c_encrypted', "encrypted: $label", $value];
        }
        foreach (['c_enc_array' => 'encrypted:array', 'c_enc_json' => 'encrypted:json'] as $column => $cast) {
            $cases[] = [$column, "$cast: map", ['a' => 1, 'b' => [true, null, 1.5], 'c' => 'é/x']];
            $cases[] = [$column, "$cast: list", [1, 2, 3]];
            $cases[] = [$column, "$cast: empty array", []];
            $cases[] = [$column, "$cast: empty object", new \stdClass];
            $cases[] = [$column, "$cast: text", 'a/b é'];
            $cases[] = [$column, "$cast: json text", '{"a":1}'];
            $cases[] = [$column, "$cast: integer", 7];
            $cases[] = [$column, "$cast: null", null];
        }
        $cases[] = ['c_enc_collection', 'encrypted:collection: collection', collect(['x' => 1, 'y' => [2]])];
        $cases[] = ['c_enc_collection', 'encrypted:collection: map', ['a' => 1]];
        $cases[] = ['c_enc_collection', 'encrypted:collection: empty array', []];
        $cases[] = ['c_enc_collection', 'encrypted:collection: text', 'one'];
        $cases[] = ['c_enc_collection', 'encrypted:collection: null', null];
        $cases[] = ['c_enc_object', 'encrypted:object: map', ['a' => 1]];
        $cases[] = ['c_enc_object', 'encrypted:object: nested object', (object) ['a' => (object) ['b' => 2]]];
        $cases[] = ['c_enc_object', 'encrypted:object: empty object', new \stdClass];
        $cases[] = ['c_enc_object', 'encrypted:object: list', [1, 2]];
        $cases[] = ['c_enc_object', 'encrypted:object: null', null];
        $cases[] = ['c_array_object', 'AsEncryptedArrayObject: map', ['a' => 1, 'b' => 'é/x']];
        $cases[] = ['c_array_object', 'AsEncryptedArrayObject: array object', new ArrayObject(['k' => 'v'])];
        $cases[] = ['c_array_object', 'AsEncryptedArrayObject: list', [1, 2]];
        $cases[] = ['c_array_object', 'AsEncryptedArrayObject: empty array', []];
        $cases[] = ['c_array_object', 'AsEncryptedArrayObject: null', null];
        $cases[] = ['c_collection', 'AsEncryptedCollection: collection', collect([1, 2])];
        $cases[] = ['c_collection', 'AsEncryptedCollection: map', ['a' => 1]];
        $cases[] = ['c_collection', 'AsEncryptedCollection: empty array', []];
        $cases[] = ['c_collection', 'AsEncryptedCollection: text', 'one'];
        $cases[] = ['c_collection', 'AsEncryptedCollection: null', null];
        $cases[] = ['c_hashed', 'hashed: text', 'correct horse'];
        $cases[] = ['c_hashed', 'hashed: empty text', ''];
        $cases[] = ['c_hashed', 'hashed: 73 bytes', str_repeat('p', 73)];
        $cases[] = ['c_hashed', 'hashed: NUL byte', "a\0b"];
        $cases[] = ['c_hashed', 'hashed: bcrypt hash, cost 4', $given('hashed: bcrypt hash, cost 4', fn () => password_hash('kept', PASSWORD_BCRYPT, ['cost' => 4]))];
        $cases[] = ['c_hashed', 'hashed: bcrypt hash, cost 10', $given('hashed: bcrypt hash, cost 10', fn () => password_hash('too slow', PASSWORD_BCRYPT, ['cost' => 10]))];
        $cases[] = ['c_hashed', 'hashed: $2a$ hash', '$2a$04$abcdefghijklmnopqrstuuMBtpUPnyEJQ6cUjzr6DGG8m4LjATsnu'];
        $cases[] = ['c_hashed', 'hashed: argon2id hash', '$argon2id$v=19$m=65536,t=4,p=1$c29tZXNhbHQ$RdescudvJCsgt3ub+b+dWRWJTmaaJObG'];
        $cases[] = ['c_hashed', 'hashed: null', null];

        return $cases;
    }

    /**
     * Texts stored without the cast: [column, label, stored]. A payload is random, so a check
     * reads the table's own.
     *
     * @param  array<string, array<string, mixed>>  $old
     * @return list<array{string, string, string}>
     */
    private static function readCases(array $old): array
    {
        $other = new Encrypter(base64_decode(self::OTHER_KEY), (string) config('app.cipher'));
        $stored = fn (string $label, callable $make) => $old[$label]['stored'] ?? $make();
        $cases = [];
        foreach (self::CASTS as $column => $cast) {
            if ($cast === 'hashed') {
                continue;
            }
            $name = class_exists($cast) ? class_basename($cast) : $cast;
            $label = "$name: another key's payload";
            $cases[] = [$column, $label, $stored($label, fn () => $other->encryptString('{"a":1}'))];
            $cases[] = [$column, "$name: plaintext", '{"a":1}'];
            $label = "$name: a payload of non-JSON text";
            $cases[] = [$column, $label, $stored($label, fn () => Crypt::encryptString('not json'))];
            $label = "$name: a payload of a JSON scalar";
            $cases[] = [$column, $label, $stored($label, fn () => Crypt::encryptString('"one"'))];
        }

        return $cases;
    }

    /**
     * update() of `column->path` on a row the cast wrote: [column, label, first value, path, value].
     *
     * @return list<array{string, string, mixed, string, mixed}>
     */
    private static function pathCases(): array
    {
        return [
            ['c_enc_array', 'encrypted:array: update column->a', ['a' => 1, 'b' => 2], 'a', 5],
            ['c_enc_collection', 'encrypted:collection: update column->a', ['a' => 1], 'a', 5],
            ['c_enc_object', 'encrypted:object: update column->a', ['a' => 1], 'a', 5],
            ['c_array_object', 'AsEncryptedArrayObject: update column->a', ['a' => 1], 'a', 5],
            ['c_collection', 'AsEncryptedCollection: update column->a', ['a' => 1], 'a', 5],
        ];
    }

    /** @return array<string, mixed> */
    private static function written(string $column, string $label, mixed $given, string $major): array
    {
        $case = [
            'cast' => self::CASTS[$column],
            'column' => $column,
            'label' => $label,
            'given_kind' => get_debug_type($given),
            'given' => json_encode($given),
            'thrown' => null,
            'raw' => null,
            'plain' => null,
            'hash' => null,
            'read_kind' => null,
            'read' => null,
            'array' => null,
            'dirty' => [$major => null],
        ];
        try {
            $row = SecureRow::create([$column => $given]);
        } catch (\Throwable $e) {
            $case['thrown'] = ['class' => get_class($e), 'message' => $e->getMessage()];

            return $case;
        }
        $raw = DB::connection(self::CONNECTION)->table('secure_rows')->where('id', $row->id)->value($column);
        $case['raw'] = $raw;
        if ($raw !== null && self::CASTS[$column] !== 'hashed') {
            $case['plain'] = Crypt::decryptString($raw);
        }
        if ($raw !== null && self::CASTS[$column] === 'hashed') {
            $info = password_get_info($raw);
            $case['hash'] = [
                'algo' => $info['algoName'],
                'cost' => $info['options']['cost'] ?? null,
                'kept' => $raw === $given,
                'check' => Hash::check($given, $raw),
            ];
        }
        $fresh = SecureRow::query()->findOrFail($row->id);
        $value = $fresh->{$column};
        $case['read_kind'] = get_debug_type($value);
        $case['read'] = json_encode($value);
        $case['array'] = json_encode($fresh->toArray()[$column]);
        $again = SecureRow::query()->findOrFail($row->id);
        try {
            $again->{$column} = $given;
            $case['dirty'][$major] = $again->isDirty($column);
        } catch (\Throwable $e) {
            $case['dirty'][$major] = get_class($e);
        }

        return $case;
    }

    /** @return array<string, mixed> */
    private static function read(string $column, string $label, string $stored): array
    {
        $id = DB::connection(self::CONNECTION)->table('secure_rows')->insertGetId([$column => $stored]);
        $case = [
            'cast' => self::CASTS[$column],
            'column' => $column,
            'label' => $label,
            'stored' => $stored,
            'thrown' => null,
            'read_kind' => null,
            'read' => null,
            'array' => null,
        ];
        $row = SecureRow::query()->findOrFail($id);
        try {
            $value = $row->{$column};
            $case['read_kind'] = get_debug_type($value);
            $case['read'] = json_encode($value);
            $case['array'] = json_encode($row->toArray()[$column]);
        } catch (\Throwable $e) {
            $case['thrown'] = ['class' => get_class($e), 'message' => $e->getMessage()];
        }

        return $case;
    }

    /** @return array<string, mixed> */
    private static function pathWritten(string $column, string $label, mixed $first, string $path, mixed $value): array
    {
        $case = ['cast' => self::CASTS[$column], 'column' => $column, 'label' => $label, 'outcome' => []];
        $row = SecureRow::create([$column => $first]);
        $major = (string) (int) app()->version();
        try {
            $row->update(["$column->$path" => $value]);
            $raw = DB::connection(self::CONNECTION)->table('secure_rows')->where('id', $row->id)->value($column);
            try {
                $plain = Crypt::decryptString($raw);
                $outcome = ['payload' => true, 'plain' => $plain];
            } catch (\Throwable) {
                $outcome = ['payload' => false, 'raw' => $raw];
            }
        } catch (\Throwable $e) {
            $outcome = ['thrown' => ['class' => get_class($e), 'message' => $e->getMessage()]];
        }
        $case['outcome'][$major] = $outcome;

        return $case;
    }

    /**
     * The table's cases by label.
     *
     * @param  list<array<string, mixed>>  $cases
     * @return array<string, array<string, mixed>>
     */
    private static function byLabel(array $cases): array
    {
        $out = [];
        foreach ($cases as $case) {
            $out[$case['label']] = $case;
        }

        return $out;
    }

    /**
     * The cases as both majors share them: payloads and hashes left out, and of the field kept per
     * major only this major's.
     *
     * @param  list<array<string, mixed>>  $cases
     * @return list<array<string, mixed>>
     */
    private static function shared(array $cases, ?string $perMajor, string $major): array
    {
        return array_map(function (array $case) use ($perMajor, $major) {
            if (isset($case['raw']) && ! ($case['hash']['kept'] ?? false)) {
                $case['raw'] = 'random';
                // A hash is what the model reads back.
                if ($case['hash'] !== null) {
                    $case['read'] = 'random';
                    $case['array'] = 'random';
                }
            }
            unset($case['stored']);
            if ($perMajor !== null) {
                $case[$perMajor] = $case[$perMajor][$major] ?? 'missing';
            }

            return $case;
        }, $cases);
    }

    /**
     * This major's cases into the table: the cases themselves stay the table's (a write on a
     * second major must give the same shared results), the field kept per major gets this
     * major's entry.
     *
     * @param  list<array<string, mixed>>|null  $old
     * @param  list<array<string, mixed>>  $new
     * @return list<array<string, mixed>>
     */
    private static function merge(?array $old, array $new, string $major, ?string $perMajor): array
    {
        if ($old === null || count($old) !== count($new)) {
            return $new;
        }
        $out = [];
        foreach ($new as $i => $case) {
            $kept = $old[$i];
            if ($kept['label'] !== $case['label'] || self::shared([$kept], $perMajor, $major) != self::shared([$case], $perMajor, $major)) {
                if ($perMajor === null) {
                    throw new \LogicException("{$case['label']}: Laravel $major differs from the table");
                }
                $a = self::shared([$kept], $perMajor, $major)[0];
                $b = self::shared([$case], $perMajor, $major)[0];
                unset($a[$perMajor], $b[$perMajor]);
                if ($a != $b) {
                    throw new \LogicException("{$case['label']}: Laravel $major differs from the table");
                }
            }
            if ($perMajor !== null) {
                $kept[$perMajor][$major] = $case[$perMajor][$major];
                ksort($kept[$perMajor]);
            }
            $out[] = $kept;
        }

        return $out;
    }

    /** @return array<string, string> */
    private static function produced(?array $old, string $major): array
    {
        $produced = $old['produced'] ?? [];
        $produced['laravel_'.$major] = app()->version();
        ksort($produced);

        return $produced;
    }
}

class SecureRow extends Model
{
    protected $connection = 'secure_casts';

    protected $table = 'secure_rows';

    protected $guarded = [];

    public $timestamps = false;

    protected function casts(): array
    {
        return SecureCastsTest::CASTS;
    }
}
