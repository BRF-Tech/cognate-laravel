<?php

namespace Tests\Feature;

use PHPUnit\Framework\TestCase;

/**
 * mb_strtolower() as PHP answers it (php/tests/fixtures/mb-case.json), on the texts of
 * php/tests/fixtures/mb-case-texts.php: Unicode's full lowercase mapping with no language's
 * rules, and, from PHP 8.3, the final-sigma rule (a capital sigma preceded by a cased letter and
 * not followed by one, case-ignorable characters skipped on either side, lowers to final sigma),
 * which mbstring applies 64 code points at a time: past a chunk's edge its look-ahead and
 * look-back test cased before case-ignorable, and its look-back sees only the previous chunk's
 * lowered code points the current chunk hasn't overwritten. Both runtimes' tests rebuild the same
 * texts and check PHP's answers (Rust: php.rs; Go: php/php_test.go), so this test keeps the table
 * PHP's on every PHP it runs on.
 *
 * COGNATE_MB_CASE_WRITE=1 writes the table: anew when its texts changed; otherwise every answer
 * must be the table's, and this PHP's version joins `php`.
 */
class MbCaseTest extends TestCase
{
    private const TABLE = __DIR__.'/../../../../../php/tests/fixtures/mb-case.json';

    private const TEXTS = __DIR__.'/../../../../../php/tests/fixtures/mb-case-texts.php';

    public function test_mb_strtolower_answers_each_text_as_the_table_says(): void
    {
        $texts = require self::TEXTS;
        $lower = static fn (array $list): array => array_map(
            static fn (string $text): array => [$text, mb_strtolower($text)],
            $list,
        );
        $rows = $lower($texts['picked']);
        $generated = $lower($texts['generated']);
        $all = [...$rows, ...$generated];

        if (getenv('COGNATE_MB_CASE_WRITE') === '1') {
            $php = [PHP_VERSION];
            if (is_file(self::TABLE)) {
                $old = json_decode((string) file_get_contents(self::TABLE), true, 512, JSON_THROW_ON_ERROR);
                $same = array_column($old['rows'], 0) === array_column($rows, 0)
                    && $old['generated']['seed'] === $texts['seed']
                    && array_column($old['generated']['rows'], 0) === array_column($generated, 0);
                if ($same) {
                    foreach ([...$old['rows'], ...$old['generated']['rows']] as $i => $row) {
                        $this->assertSame($row, $all[$i], 'PHP '.PHP_VERSION.' answers otherwise than PHP '.implode(', ', $old['php']).': '.json_encode($row[0]));
                    }
                    $php = array_values(array_unique([...$old['php'], PHP_VERSION]));
                    sort($php, SORT_NATURAL);
                }
            }
            $table = [
                'format' => 'cognate.mb-case/1',
                'about' => 'mb_strtolower() as PHP answers it, with the internal encoding UTF-8, on the texts of php/tests/fixtures/mb-case-texts.php: `rows` = [text, PHP\'s answer] for the hand-picked texts, `generated` the seeded corpus around mbstring\'s 64-code-point chunk edges (its seed, how many texts it makes, and the same rows); `php` = the PHP versions that wrote or confirmed every row. Unicode\'s full lowercase mapping with no language\'s rules, and from PHP 8.3 the final-sigma rule, which mbstring applies 64 code points at a time: past a chunk\'s edge its look-ahead and look-back test cased before case-ignorable, and its look-back sees only the previous chunk\'s lowered code points the current chunk hasn\'t overwritten. Written and checked by examples/medialibrary/php/tests/Feature/MbCaseTest.php; the Rust runtime (php.rs) and the Go runtime (php/php_test.go) rebuild the texts and check every answer.',
                'php' => $php,
                'rows' => $rows,
                'generated' => ['seed' => $texts['seed'], 'count' => count($generated), 'rows' => $generated],
            ];
            file_put_contents(self::TABLE, json_encode($table, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR)."\n");
            $this->markTestSkipped('wrote '.realpath(self::TABLE).' (PHP '.implode(', ', $php).')');
        }

        $table = json_decode((string) file_get_contents(self::TABLE), true, 512, JSON_THROW_ON_ERROR);
        $this->assertSame($texts['seed'], $table['generated']['seed'], 'the table\'s seed');
        $this->assertSame(count($generated), $table['generated']['count'], 'the table\'s count');
        $this->assertCount($table['generated']['count'], $table['generated']['rows'], 'the table\'s generated rows');
        $this->assertSame(array_column($table['rows'], 0), array_column($rows, 0), 'the table\'s texts');
        $this->assertSame(array_column($table['generated']['rows'], 0), array_column($generated, 0), 'the table\'s generated texts');
        foreach ([...$table['rows'], ...$table['generated']['rows']] as $i => $row) {
            $this->assertSame($row, $all[$i], json_encode($row[0]));
        }
    }
}
