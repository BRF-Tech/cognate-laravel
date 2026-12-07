<?php

declare(strict_types=1);

/*
 * PHP's own serialize() of plain values, for tests/php_serialize.rs (the generated app's cache
 * codec, templates/laravel-rust-0.1/php_serialize.rs). Writes php-serialize-cases.json:
 *
 *   php crates/cognate-gen/tests/fixtures/php-serialize-cases.php > crates/cognate-gen/tests/fixtures/php-serialize-cases.json
 *
 * Each case is the value as a tree (types kept exactly: an integer as its decimal text, a float
 * as its eight bytes, a string as base64, an array as its keys and values in order) and the bytes
 * serialize() wrote (base64). serialize_precision is PHP's default, -1.
 */

ini_set('serialize_precision', '-1');

function tree(mixed $v): array
{
    return match (true) {
        $v === null => ['null'],
        is_bool($v) => ['bool', $v],
        is_int($v) => ['int', (string) $v],
        is_float($v) => ['float', bin2hex(pack('E', $v))],
        is_string($v) => ['str', base64_encode($v)],
        is_array($v) => ['array', array_map(
            fn ($k) => [is_int($k) ? ['int', (string) $k] : ['str', base64_encode($k)], tree($v[$k])],
            array_keys($v),
        )],
    };
}

$cases = [
    null, true, false,
    0, 1, -1, 42, PHP_INT_MAX, PHP_INT_MIN,
    0.0, -0.0, 1.0, -2.5, 0.1, 0.1 + 0.2, 1 / 3, 100.0, 1e14, 1e15, 1e16, 1e17, 1e25, 1.5e-7,
    0.0001, 0.00001, 123456789012345678.0, 842892308120621.25, 5e-324, PHP_FLOAT_MAX, PHP_FLOAT_EPSILON,
    INF, -INF, NAN,
    '', 'a', 'Grüße, çay', "quote \" inside", "nul\0byte", "two\nlines", 'a:1:{i:0;N;}', '{"json":true}',
    [], [1, 2, 3], ['a' => 1, 'b' => [true, null]], [5 => 'x', 2 => 'y'], [1 => 'a'],
    ['10' => 'numeric text key'], ['01' => 'leading zero'], ['-5' => 'negative'], ['-0' => 'minus zero'],
    ['9223372036854775807' => 'max'], ['9223372036854775808' => 'past max'], [' 1' => 'space'],
    ['id' => 7, 'title' => 'Shelf', 'ratio' => 0.75, 'tags' => ['a', 'b'], 'meta' => [], 'gone' => null],
    [['code' => 'P1', 'rows' => [['n' => 1, 'w' => 1.0], ['n' => 2, 'w' => 2.5]]], ['code' => 'P2', 'rows' => []]],
    [0 => 'a', 2 => 'c'], [1 => 'b', 0 => 'a'], ['x' => ['y' => ['z' => ['deep' => -0.0]]]],
];

$out = [];
foreach ($cases as $v) {
    $out[] = ['tree' => tree($v), 'serialized' => base64_encode(serialize($v))];
}
echo json_encode(['format' => 'cognate.php-serialize-cases/1', 'php' => PHP_VERSION, 'cases' => $out], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES), "\n";
