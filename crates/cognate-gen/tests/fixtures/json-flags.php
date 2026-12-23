<?php

declare(strict_types=1);

/*
 * Writes json-flags.json: what `json_encode()` with its flags, `Js::from()` and Blade's `@json` write
 * for texts, keys, lists and numbers. Run it from a Laravel app's directory (one with vendor/), with
 * APP_KEY set:
 *
 *   php crates/cognate-gen/tests/fixtures/json-flags.php > crates/cognate-gen/tests/fixtures/json-flags.json
 *
 * Laravel 12 and 13 write the same cases but for `Js::from()`, whose text other than ASCII Laravel 13
 * leaves as it is. `json-flags.php same` leaves that out, and `json-flags.php js`, run with Laravel 12,
 * writes it alone: json-js-12.json. The tests of the generated routes-app read them on both
 * targets (crates/cognate-gen/tests/app-tests, crates/cognate-go-gen/tests/app-tests).
 */

use Illuminate\Support\Facades\Blade;
use Illuminate\Support\Js;

$root = getcwd();
require $root.'/vendor/autoload.php';
$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

$single = [
    0, JSON_HEX_TAG, JSON_HEX_AMP, JSON_HEX_APOS, JSON_HEX_QUOT, JSON_FORCE_OBJECT, JSON_UNESCAPED_SLASHES,
    JSON_PRETTY_PRINT, JSON_UNESCAPED_UNICODE, JSON_PRESERVE_ZERO_FRACTION, JSON_UNESCAPED_LINE_TERMINATORS,
];
$hex = JSON_HEX_TAG | JSON_HEX_AMP | JSON_HEX_APOS | JSON_HEX_QUOT;
$flags = [
    ...$single,
    $hex,
    $hex | JSON_UNESCAPED_SLASHES,
    $hex | JSON_UNESCAPED_UNICODE,
    $hex | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE,
    JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE,
    JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_LINE_TERMINATORS,
    JSON_FORCE_OBJECT | JSON_PRETTY_PRINT,
    $hex | JSON_PRETTY_PRINT,
    array_sum($single),
];
$text = "</script><b class=\"x\" id='y'>&amp; a/b \\ \u{e7}\u{11f} \u{1f600} \u{2028}\u{2029} \u{7f}\u{1}\u{8}\u{c}\t\r\n";
$cases = [];
foreach ([
    '',
    $text,
    '</script>',
    '"',
    "'",
    '&',
    '<!--',
    [],
    [$text, '', "it's"],
    [$text => $text, '"' => 1, "'" => 2, '&' => 3, '<' => 4, '>' => 5, '/' => 6, "\u{e7}\u{2028}" => 7],
    ['rows' => [['name' => '<b>', 'tags' => []], ['name' => '"q"', 'tags' => ['a&b', "c'd"]]], 'empty' => []],
    [2 => 'a', 5 => 'b'],
    [[], [[]], [1, [2, [3]]]],
    [0, -1, 1.0, 2.5, -0.0, 0.1, 1e25, 1e-7, 100000.0, true, false, null],
    ['1', '1.0', '1e3', ' 1'],
    1.0,
    7,
    null,
    true,
] as $value) {
    $cases[] = [
        // json_decode($text, true) gives the value back.
        'value' => json_encode($value, JSON_PRESERVE_ZERO_FRACTION | JSON_THROW_ON_ERROR),
        'encoded' => array_map(fn (int $f) => json_encode($value, $f | JSON_THROW_ON_ERROR), $flags),
        'js' => Js::from($value)->toHtml(),
        'blade' => Blade::render('@json($value)', ['value' => $value]),
        'script' => Blade::render('<script>let a = @json($value), b = {{ Illuminate\Support\Js::from($value) }}, c = @js($value);</script>', ['value' => $value]),
    ];
}

if (($argv[1] ?? '') === 'js') {
    $cases = array_map(fn (array $c) => ['value' => $c['value'], 'js' => $c['js'], 'script' => $c['script']], $cases);
} elseif (($argv[1] ?? '') === 'same') {
    $cases = array_map(fn (array $c) => ['value' => $c['value'], 'encoded' => $c['encoded'], 'blade' => $c['blade']], $cases);
}

echo json_encode(['flags' => $flags, 'cases' => $cases], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
