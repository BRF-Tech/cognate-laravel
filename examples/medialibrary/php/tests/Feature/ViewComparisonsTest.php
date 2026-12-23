<?php

namespace Tests\Feature;

use Illuminate\Support\Facades\Blade;
use Tests\TestCase;

/**
 * `<`, `<=`, `>` and `>=` in a Blade view, as PHP answers them
 * (php/tests/fixtures/view-comparisons.json), for every pair of the values: null, bools, ints,
 * floats (NAN and the infinities among them), numeric strings (blanks around them, exponents,
 * integers past PHP's int) and other text. The generators' tests check both runtimes against it
 * (crates/cognate-gen/tests/php_views.rs and crates/cognate-go-gen/tests/app-tests).
 *
 * COGNATE_VIEW_COMPARISONS_WRITE=1 writes the table: anew when its values changed; otherwise every
 * answer must be the table's, and this PHP and Laravel join `versions`.
 */
class ViewComparisonsTest extends TestCase
{
    private const TABLE = __DIR__.'/../../../../../php/tests/fixtures/view-comparisons.json';

    /** Each value of `$a` with each of `$b`: 1 for `<`, 2 for `<=`, 4 for `>`, 8 for `>=`. */
    private const VIEW = <<<'BLADE'
        @foreach ($values as $a)
        @foreach ($values as $b){{ dechex(($a < $b ? 1 : 0) + ($a <= $b ? 2 : 0) + ($a > $b ? 4 : 0) + ($a >= $b ? 8 : 0)) }}@endforeach

        @endforeach
        BLADE;

    /** @return list<mixed> */
    private static function values(): array
    {
        return [
            null, false, true,
            0, 1, -1, 3, 7, 9, 10, 1000, PHP_INT_MAX, PHP_INT_MIN,
            0.0, -0.0, 0.5, 2.5, 3.0, 1e25, 9.2233720368547758e18, INF, -INF, NAN,
            '', ' ', '0', '00', '0.0', '-0', '3', '3.0', '+3', ' 7 ', "\t7\n", '7', '9', '10', '-1', '.5', '5.', '1e3', '1E3', '1000', '1e1000', '-1e1000',
            '9223372036854775807', '9223372036854775808', '9223372036854775809', '-9223372036854775808', '-9223372036854775809', '-9223372036854775810',
            '09223372036854775809', '12345678901234567890.5', '12345678901234567890.25', '1234567890123456789.5', '1234567890123456789.25', '1.0E+25',
            'abc', 'ABC', 'abd', 'Seeds of delta', 'T', 'é', '12abc', '1e', '0x1A', 'INF', 'NAN', 'true', 'null', 'Array', '2024-01-01', '2024-01-01 00:00:00',
        ];
    }

    public function test_a_view_compares_as_the_table_says(): void
    {
        $values = array_map(static fn (mixed $v): array => match (true) {
            $v === null => ['null', ''],
            is_bool($v) => ['bool', $v ? 'true' : 'false'],
            is_int($v) => ['int', (string) $v],
            is_float($v) => ['float', is_finite($v) ? var_export($v, true) : (string) $v],
            default => ['string', $v],
        }, self::values());
        $rows = array_values(array_filter(explode("\n", str_replace(' ', '', Blade::render(self::VIEW, ['values' => self::values()])))));
        $this->assertCount(count($values), $rows);
        foreach ($rows as $row) {
            $this->assertSame(count($values), strlen($row), $row);
        }
        $version = 'PHP '.PHP_VERSION.', Laravel '.app()->version();
        $old = is_file(self::TABLE) ? json_decode((string) file_get_contents(self::TABLE), true, 512, JSON_THROW_ON_ERROR) : null;

        if (getenv('COGNATE_VIEW_COMPARISONS_WRITE') === '1') {
            $versions = [];
            if ($old !== null && $old['values'] === $values) {
                $this->assertSame($old['rows'], $rows, $version.' answers otherwise than '.implode('; ', $old['versions']));
                $versions = $old['versions'];
            }
            $versions = array_values(array_unique([...$versions, $version]));
            sort($versions, SORT_NATURAL);
            file_put_contents(self::TABLE, json_encode([
                'format' => 'cognate.view-comparisons/1',
                'about' => 'What a Blade view\'s comparisons answer: `values` = [type, text]; `rows` = for each value `$a`, a hexadecimal digit for each value `$b`, the sum of 1 if `$a < $b`, 2 if `$a <= $b`, 4 if `$a > $b` and 8 if `$a >= $b`; `versions` = what wrote or confirmed every row. Written and checked by examples/medialibrary/php/tests/Feature/ViewComparisonsTest.php.',
                'versions' => $versions,
                'values' => $values,
                'rows' => $rows,
            ], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR)."\n");
            $this->markTestSkipped('wrote '.realpath(self::TABLE).' ('.implode('; ', $versions).')');
        }

        $this->assertNotNull($old, 'no '.self::TABLE);
        $this->assertSame($old['values'], $values);
        $this->assertSame($old['rows'], $rows);
    }
}
