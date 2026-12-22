<?php

namespace Tests\Feature;

use Illuminate\Support\Str;
use Tests\TestCase;

/**
 * Where Laravel changes a text's case, as PHP answers it (php/tests/fixtures/text-case.json):
 * `mb_strtoupper()`, `Str::ucfirst()`, a validated field's name in a message
 * (`Validator::getDisplayableAttribute()`), the `lowercase` and `uppercase` rules, and the
 * translator's `:key`, `:Key` and `:KEY`. The rows are texts whose full case mapping isn't the
 * simple one, or that an ASCII function and a Unicode one change differently. The Go runtime's
 * test carries the table's copy (php/case_test.go); the Rust translator reads it
 * (crates/cognate-gen/src/lang.rs).
 *
 * COGNATE_TEXT_CASE_WRITE=1 writes the table: anew when its inputs changed; otherwise every
 * answer must be the table's, and this PHP and Laravel join `versions`.
 */
class TextCaseTest extends TestCase
{
    private const TABLE = __DIR__.'/../../../../../php/tests/fixtures/text-case.json';

    private const TEXTS = [
        'abc XYZ 09', 'straße', 'ß', 'ﬁn', 'ﬄ', 'ŉ', 'ǰ', 'ΐ', 'ᾳ', 'ᾼ', 'ῷ', 'և', 'ǆ', 'ǅ', 'Ǆ', 'ŷ', 'ÿ', 'µ',
        'ı', 'i', 'İ', 'iİ', 'οδος', 'ς', 'ͅ', 'ſ', 'K', 'ა', 'Ა', 'ꭰ', '𐐨', 'çağrı ünal', '中文', '',
    ];

    private const NAMES = [
        'name', 'first_name', 'firstName', 'FirstName', 'URL', 'userID', 'a1B2', 'first name', 'first  name', 'first-name',
        '_x', 'x_', 'x__y', 'items.0.unitPrice', 'Été', 'étéFin', 'straßeNr', 'İl', 'ilÇe', 'ΟΔΟΣ', 'οδοςA', "a\u{A0}b",
        "a\u{2003}Bc", "tab\tbed", 'x ünlü', 'K', '9lives', 'aÀb', '',
    ];

    private const RULED = [
        'abc', 'ABC', 'Abc', '123', 'straße', 'STRASSE', 'STRAßE', 'ŉ', 'ʼN', 'ﬁ', 'ᾳ', 'ᾼ', 'ΑΙ', 'ǅ', 'İ', "i\u{307}", 'ı', 'ς',
        'οδοσ', 'οδος', 'Σ', 'ა', '中文', 1, 0, 1.5, true, false, null,
    ];

    private const LINES = [
        ['The :attribute field.', ['attribute' => 'straße']],
        [':Name, :NAME, :name', ['name' => 'straße']],
        [':Name, :NAME, :name', ['name' => 'ßa']],
        [':Name, :NAME, :name', ['name' => 'ŉ']],
        [':Name, :NAME, :name', ['name' => 'ǆ']],
        [':Name, :NAME, :name', ['name' => 'ilk']],
        [':Größe :GRÖSSE :größe', ['größe' => 'ß']],
        [':ßa :SSa :SSA', ['ßa' => 'x']],
        [':A :a', ['a' => 'ﬁn']],
        [':Ab :AB :a', ['a' => 'x', 'ab' => 'ﬁ']],
    ];

    public function test_each_text_changes_case_as_the_table_says(): void
    {
        $answers = [
            'upper' => array_map(static fn (string $t): array => [$t, mb_strtoupper($t)], self::TEXTS),
            'ucfirst' => array_map(static fn (string $t): array => [$t, Str::ucfirst($t)], self::TEXTS),
            'names' => array_map(static fn (string $n): array => [$n, validator([], [])->getDisplayableAttribute($n)], self::NAMES),
            'rules' => array_map(static fn (mixed $v): array => [
                $v,
                validator(['v' => $v], ['v' => 'lowercase'])->passes(),
                validator(['v' => $v], ['v' => 'uppercase'])->passes(),
            ], self::RULED),
            'lines' => array_map(static fn (array $l): array => [...$l, app('translator')->get($l[0], $l[1])], self::LINES),
        ];
        $answers = json_decode(json_encode($answers, JSON_THROW_ON_ERROR), true, 512, JSON_THROW_ON_ERROR);
        $version = 'PHP '.PHP_VERSION.', Laravel '.app()->version();
        $old = is_file(self::TABLE) ? json_decode((string) file_get_contents(self::TABLE), true, 512, JSON_THROW_ON_ERROR) : null;

        $major = explode('.', app()->version())[0];

        if (getenv('COGNATE_TEXT_CASE_WRITE') === '1') {
            $inputs = static fn (array $table): array => array_map(
                static fn (array $rows): array => array_map(static fn (array $row): array => [$row[0], is_array($row[1]) ? $row[1] : null], $rows),
                $table,
            );
            $table = [];
            $versions = [];
            if ($old !== null && $inputs(reset($old['answers'])) === $inputs($answers)) {
                $this->assertSame($old['answers'][$major] ?? $answers, $answers, $version.' answers otherwise than '.implode('; ', $old['versions']));
                $table = $old['answers'];
                $versions = $old['versions'];
            }
            $table[$major] = $answers;
            ksort($table);
            $versions = array_values(array_unique([...$versions, $version]));
            sort($versions, SORT_NATURAL);
            file_put_contents(self::TABLE, json_encode([
                'format' => 'cognate.text-case/1',
                'about' => 'Where Laravel changes a text\'s case, as PHP answers it, by Laravel major: `upper` = [text, mb_strtoupper()], `ucfirst` = [text, Str::ucfirst()] (mb_ucfirst() on 13, the upper case on 12), `names` = [field, Validator::getDisplayableAttribute()], `rules` = [value, whether `lowercase` passes, whether `uppercase` passes], `lines` = [line, replacements, the translator\'s answer]; `versions` = what wrote or confirmed every row. Written and checked by examples/medialibrary/php/tests/Feature/TextCaseTest.php.',
                'versions' => $versions,
                'answers' => $table,
            ], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_PRESERVE_ZERO_FRACTION | JSON_THROW_ON_ERROR)."\n");
            $this->markTestSkipped('wrote '.realpath(self::TABLE).' ('.implode('; ', $versions).')');
        }

        $this->assertNotNull($old, 'no '.self::TABLE);
        $this->assertArrayHasKey($major, $old['answers'], 'no answers of Laravel '.$major);
        $this->assertSame($old['answers'][$major], $answers);
    }
}
