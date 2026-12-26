<?php

// compare.php <php.json> <target.json> <name>: each answer of the target is PHP's (status, body and
// the rows after it), or a 501 that names its reason and changed no row. Anything else is WRONG.
[$_, $php, $target, $name] = $argv;
$a = json_decode(file_get_contents($php), true);
$b = json_decode(file_get_contents($target), true);
if (! $a || count($a) !== count($b)) {
    exit("no answers to compare\n");
}
// What the tables hold before a request: the rows most reads leave.
$reads = array_filter($a, fn ($x) => str_starts_with($x['case'], 'GET'));
$held = array_count_values(array_column($reads, 'rows'));
arsort($held);
$seed = array_key_first($held);
$n = ['same' => 0, '501' => 0, 'wrong' => 0];
$by = [];
foreach ($a as $i => $x) {
    $y = $b[$i];
    preg_match('#^(\w+) ([\w/.]*)#', $x['case'], $m);
    $k = "$m[1] ".preg_replace('#^(\w+)/\d+\w*#', '$1/N', $m[2]);
    $by[$k] ??= ['same' => 0, '501' => 0, 'wrong' => 0];
    if ($y['code'] === 501) {
        $kind = $y['rows'] === ($y['seed'] ?? $seed) || str_contains($x['case'], '(huge)') ? '501' : 'wrong';
        echo "501 $x[case] php=$x[code] ".preg_replace('/\s+/', ' ', substr($y['body'], 0, 170))."\n";
    } elseif ($x === $y || $x['code'] === 500 && $y['code'] === 500 && $x['rows'] === $y['rows']) {
        $kind = 'same';
    } else {
        $kind = 'wrong';
    }
    $n[$kind]++;
    $by[$k][$kind]++;
    if ($kind === 'wrong') {
        echo "WRONG $name $x[case]\n";
        if ($x['code'] !== $y['code']) {
            echo "   PHP answers $x[code], the target $y[code]\n";
        }
        foreach (array_diff(array_keys($x + $y), ['case', 'code', 'seed']) as $part) {
            $x[$part] ??= '-';
            $y[$part] ??= '-';
            if ($x[$part] !== $y[$part]) {
                $from = max(0, strspn($x[$part] ^ $y[$part], "\0") - 60);
                echo "   PHP    $x[code] $part ".substr($x[$part], $from, 260)."\n   target $y[code] ".substr($y[$part], $from, 260)."\n";
            }
        }
    }
}
foreach ($by as $k => $c) {
    // A route that never answers as PHP does would make this comparison say nothing.
    echo "BY $name $k ".json_encode($c).($c['same'] === 0 ? ' NEVER-PHP' : '')."\n";
}
echo "SCORE $name ".json_encode($n)."\n";
exit($n['wrong'] === 0 && $n['same'] > 0 ? 0 : 1);
