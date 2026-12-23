<?php

declare(strict_types=1);

/*
 * input-trim.json: the characters `Str::trim()` takes off, as ranges, and what the global
 * `TrimStrings` and `ConvertEmptyStringsToNull` leave of an input. `except` is the app's own list
 * (`trimStrings(except: [..])`). From a Laravel app's directory:
 *
 *   php <repo>/crates/cognate-gen/tests/fixtures/input-trim.php > <out>
 *
 * The tests run both targets' code on the same file.
 */
use Illuminate\Foundation\Http\Middleware\ConvertEmptyStringsToNull;
use Illuminate\Foundation\Http\Middleware\TrimStrings;
use Illuminate\Http\Request;
use Illuminate\Support\Str;

require getcwd().'/vendor/autoload.php';

$ranges = [];
for ($c = 0; $c <= 0x10FFFF; $c++) {
    if (($c >= 0xD800 && $c <= 0xDFFF) || Str::trim(mb_chr($c).'a'.mb_chr($c)) !== 'a') {
        continue;
    }
    $last = array_key_last($ranges);
    if ($last !== null && $ranges[$last][1] === $c - 1) {
        $ranges[$last][1] = $c;
    } else {
        $ranges[] = [$c, $c];
    }
}
$inputs = [
    [[], '{"name":" a b ","password":" a ","current_password":" ","password_confirmation":"","Password":" a "}'],
    [[], '{"user":{"password":" a ","name":" b "},"list":[" a "," ",["\u0000"]],"n":7,"t":true,"z":null}'],
    [[], '{"x":"\u0000","y":"\u200b\u3164a\u00ad","m":"a\u200bb"}'],
    [['note'], '{"note":" a ","notes":" a ","user":{"note":" a "},"password":" a "}'],
    [['lines.*'], '{"lines":[" a ",{"b":" c "}],"lines.x":" a ","line":" a "}'],
    [['*_text', 'a.*.c'], '{"_text":" a ","my_text":" a ","my_texts":" a ","a":{"b":{"c":" x ","d":" x "},"c":" x "}}'],
    [['*'], '{"x":" a ","y":""}'],
];
$cases = [];
foreach ($inputs as [$except, $input]) {
    TrimStrings::flushState();
    TrimStrings::except($except);
    $request = Request::create('/', 'POST', server: ['CONTENT_TYPE' => 'application/json'], content: $input);
    (new TrimStrings)->handle($request, fn ($request) => (new ConvertEmptyStringsToNull)->handle($request, fn () => null));
    $cases[] = ['except' => $except, 'input' => json_decode($input), 'output' => $request->json()->all()];
}
echo json_encode(['trims' => $ranges, 'cases' => $cases], JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR), "\n";
