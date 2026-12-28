<?php

declare(strict_types=0);

// Run with each 64-bit PHP CLI: php tools/vectors/php-values.php > values-8.3.json
// Merge with any one of them: php tools/vectors/php-values.php --merge values-*.json
// Redirect the merged output to crates/cognate-gen/tests/fixtures/php-values.json.
error_reporting(E_ALL);
ini_set('precision', '14');
ini_set('serialize_precision', '-1');
setlocale(LC_ALL, 'C');
if (PHP_INT_SIZE !== 8 || PHP_VERSION_ID < 80300) {
    throw new RuntimeException('Requires 64-bit PHP 8.3 or later');
}

function tagged(mixed $v): array
{
    if (is_array($v)) {
        $entries = [];
        foreach ($v as $key => $item) {
            $entries[] = [tagged($key), tagged($item)];
        }

        return ['array', $entries];
    }

    return match (gettype($v)) {
        'NULL' => ['null'],
        'boolean' => ['bool', $v],
        'integer' => ['int', (string) $v],
        'double' => ['float', bin2hex(pack('E', $v))],
        'string' => ['str', base64_encode($v)],
    };
}

// Invoke through PHP's weak internal call boundary. Type errors then carry the
// parameter name and type without embedding the checkout's path or a line number.
function int_param(int $x): int
{
    return $x;
}

function str_param(string $x): string
{
    return $x;
}

function operate(string $op, array $args): mixed
{
    $a = $args[0];
    $b = $args[1] ?? null;

    return match ($op) {
        'to_int' => (int) $a,
        'to_float' => (float) $a,
        'to_bool' => (bool) $a,
        'to_array' => (array) $a,
        'div' => $a / $b,
        'mod' => $a % $b,
        'pow' => $a ** $b,
        'neg' => -$a,
        'intdiv' => intdiv($a, $b),
        'shl' => $a << $b,
        'shr' => $a >> $b,
        'lt' => $a < $b,
        'le' => $a <= $b,
        'eq' => $a == $b,
        'identical' => $a === $b,
        'spaceship' => $a <=> $b,
        'key' => array_key_first([$a => 1]),
        'array_get' => $a[$b],
        'number_format' => number_format($a, $b),
        'json_decode' => json_decode($a, true),
        'implode' => implode($a, $b),
        'sprintf' => sprintf($a, $b),
        'hexdec' => hexdec($a),
        'min' => min($a, $b),
        'max' => max($a, $b),
        'array_sum' => array_sum($a),
        'trim' => trim($a),
        'is_numeric' => is_numeric($a),
        'int_param' => (new ReflectionFunction('int_param'))->invoke($a),
        'str_param' => (new ReflectionFunction('str_param'))->invoke($a),
        'to_str' => (string) $a,
        'add' => $a + $b,
        'sub' => $a - $b,
        'mul' => $a * $b,
        'round' => round($a, $b),
        'json_encode' => json_encode($a, $b),
    };
}

function inputs(): Generator
{
    $numbers = [
        0, 1, -1, 2, -2, 2147483647, 2147483648, 2147483649, -2147483647, -2147483648, -2147483649,
        PHP_INT_MAX - 1, PHP_INT_MAX, PHP_INT_MIN, PHP_INT_MIN + 1,
        9007199254740991, 9007199254740992, 9007199254740993,
        9.2233720368547758e18, -9.2233720368547758e18, 1e19, -1e19, 1e300,
        0.1 + 0.2, 0.5, 1.5, 2.5, 1.005, 1.955, 5.055, -0.0, NAN, INF, -INF,
        1857.0249999999999, 57.49999999999999, 0.49999999999999994, -5e-324,
        9223372036854774784.0, -9223372036854777856.0, -1.5, 1.0,
    ];
    $values = [...$numbers, '', '0', ' 1', '1 ', '1e3', '0x1F', '1_000',
        '9223372036854775807', '9223372036854775808', '-9223372036854775809', '1e1000',
        '1e19', '-1e19', '1.5', 'abc', '12abc', "\f1", null, true, false, [],
        [2 => 1, 'x' => -0.0, 0 => 'zero'], [1, 2, '3'], "\xff",
    ];
    foreach (['to_int', 'to_str', 'to_float', 'to_bool', 'to_array', 'neg', 'key', 'json_decode',
        'hexdec', 'array_sum', 'trim', 'is_numeric', 'int_param', 'str_param'] as $op) {
        foreach ($values as $value) {
            yield [$op, [$value]];
        }
    }
    // Cover both operand orders, including the adjacent integers a double cannot separate.
    $edges = [0, 1, -1, 2, -2, 2147483648, -2147483649, PHP_INT_MIN, PHP_INT_MIN + 1, PHP_INT_MAX - 1,
        PHP_INT_MAX, 9007199254740991, 9007199254740992, 9007199254740993, 9007199254740992.0,
        9.2233720368547758e18, -9.2233720368547758e18, 1e19, -1e19, 1e300, 1.5, -0.0, INF, -INF, NAN];
    foreach (['add', 'sub', 'mul', 'div', 'mod', 'pow', 'intdiv', 'shl', 'shr',
        'lt', 'le', 'eq', 'identical', 'spaceship', 'min', 'max'] as $op) {
        foreach ($edges as $a) {
            foreach ($edges as $b) {
                yield [$op, [$a, $b]];
            }
        }
        foreach (array_slice($values, count($numbers)) as $value) {
            foreach ([1, PHP_INT_MAX] as $other) {
                yield [$op, [$value, $other]];
                yield [$op, [$other, $value]];
            }
        }
    }
    foreach ($values as $value) {
        foreach ([-2, 0, 1, 2, 3] as $places) {
            yield ['round', [$value, $places]];
            yield ['number_format', [$value, $places]];
        }
        foreach ([0, JSON_PRESERVE_ZERO_FRACTION, JSON_THROW_ON_ERROR, JSON_PARTIAL_OUTPUT_ON_ERROR] as $flags) {
            yield ['json_encode', [$value, $flags]];
        }
    }
    $map = [0 => 'zero', 1 => 'one', -1 => 'negative', '' => 'empty', '01' => 'padded',
        PHP_INT_MIN => 'low', PHP_INT_MAX => 'high', '9223372036854775808' => 'outside'];
    foreach ($values as $value) {
        // An undefined key is printed verbatim in the warning. Keep diagnostic
        // text representable as JSON, while testing arbitrary bytes as values.
        if ($value !== "\xff") {
            yield ['array_get', [$map, $value]];
        }
        foreach (['%d', '%s', '%.2f', '%.14g', '%x'] as $format) {
            yield ['sprintf', [$format, $value]];
        }
        yield ['implode', [',', [$value, 0]]];
    }
    foreach (['[1,-0.0,1e19]', '{"0":"a","01":2}', 'null', 'false', '"abc"', '1.0', '{'] as $text) {
        yield ['json_decode', [$text]];
    }
    foreach ([[PHP_INT_MAX, 1], [PHP_INT_MIN, -1], [1e19, -1e19, 0.5], ['12abc', 'abc', null, false, []]] as $array) {
        yield ['array_sum', [$array]];
    }
}

function measure(): array
{
    $minor = PHP_MAJOR_VERSION.'.'.PHP_MINOR_VERSION;
    $cases = [];
    foreach (inputs() as [$op, $args]) {
        $raised = [];
        set_error_handler(static function (int $severity, string $message) use (&$raised): bool {
            $raised[] = [match ($severity) {
                E_WARNING => 'warning',
                E_DEPRECATED => 'deprecated',
                E_NOTICE => 'notice',
            }, $message];

            return true;
        });
        try {
            $result = ['value' => tagged(operate($op, $args))];
        } catch (Throwable $error) {
            $result = ['throws' => [get_class($error), $error->getMessage()]];
        } finally {
            restore_error_handler();
        }
        $cases[] = ['op' => $op, 'args' => array_map('tagged', $args),
            'results' => [['php' => [$minor], ...$result, 'raised' => $raised]]];
    }

    return ['php' => [$minor => PHP_VERSION], 'cases' => $cases];
}

function combine(array $files): array
{
    $versions = [];
    $cases = [];
    $groups = [];
    foreach ($files as $path) {
        $run = json_decode(file_get_contents($path), true, flags: JSON_THROW_ON_ERROR);
        $minor = array_key_first($run['php']);
        if (count($run['php']) !== 1 || isset($versions[$minor]) || ! $run['cases']
            || ($versions && count($cases) !== count($run['cases']))) {
            throw new RuntimeException('Expected one complete run per version');
        }
        $versions += $run['php'];
        foreach ($run['cases'] as $i => $case) {
            $id = ['op' => $case['op'], 'args' => $case['args']];
            if (($cases[$i] ?? $id) !== $id || count($case['results']) !== 1 || $case['results'][0]['php'] !== [$minor]) {
                throw new RuntimeException("Input mismatch at case $i");
            }
            $cases[$i] = $id;
            $result = $case['results'][0];
            unset($result['php']);
            $groups[$i][$minor] = $result;
        }
    }
    foreach (['8.3', '8.4', '8.5'] as $required) {
        if (! isset($versions[$required])) {
            throw new RuntimeException("Missing PHP $required");
        }
    }
    uksort($versions, 'version_compare');
    foreach ($cases as $i => &$case) {
        $results = [];
        foreach ($versions as $minor => $_) {
            $result = $groups[$i][$minor];
            $key = serialize($result);
            $results[$key] ??= ['php' => [], ...$result];
            $results[$key]['php'][] = $minor;
        }
        $case['results'] = array_values($results);
    }

    return ['php' => $versions, 'cases' => $cases];
}

$run = match ($argv[1] ?? '') {
    '' => measure(),
    '--merge' => combine(array_slice($argv, 2)),
    default => throw new InvalidArgumentException('Use --merge with one file per version'),
};
$flags = JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES;
echo '{"php":', json_encode($run['php'], $flags), ',"cases":[', "\n";
foreach ($run['cases'] as $i => $case) {
    echo $i ? ",\n" : '', json_encode($case, $flags);
}
echo "\n]}\n";
