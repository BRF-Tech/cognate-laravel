<?php

/*
 * The texts of php/tests/fixtures/mb-case.json, which the example app's MbCaseTest lowers with
 * mb_strtolower() on each PHP it runs on. Returns `picked`, the hand-picked texts, and
 * `generated`, a seeded corpus around mbstring's chunk edges, with its `seed`.
 *
 * mbstring lowers a text 64 code points at a time (php_unicode_convert_case): past a chunk's edge
 * its final-sigma look-ahead and look-back test cased before case-ignorable, and the look-back
 * sees only the previous chunk's lowered code points the current chunk hasn't overwritten yet.
 * The picked texts put a sigma at and around the first edge; the generated ones mix ASCII, 2-, 3-
 * and 4-byte letters, uncased characters, case-ignorables, U+0130 and sigma, with a sigma at code
 * point 63 to 66 or 127 to 130.
 *
 * The generator is xorshift32 (Marsaglia; x ^= x << 13, x ^= x >> 17, x ^= x << 5, modulo 2^32),
 * `next(n)` = the next state modulo n. Both runtimes' tests rebuild the same texts with a port of
 * this file, so change it only together with them.
 */

$picked = [
    'ΟΔΟΣ', 'Σ', 'ΣΣ', 'ΑΣΑ', 'ΑΣ Α', 'ΑΣ.', 'Α.Σ', "ΑΣ'Α", "ΑΣ\u{2019}Α", "Α\u{301}Σ", "\u{386}Σ",
    '1Σ', "\u{1C5}Σ", "\u{AA}Σ", "ΑΣ\u{2B0}", "ΑΣ\u{2B0} x", "ΑΣ\u{2B0}Α", "Α\u{2B0}Σ", "1\u{2B0}Σ",
    'İSTANBUL', 'ÇAĞRI Ünal', 'ABC', '',
];
for ($k = 60; $k < 68; $k++) {
    $picked[] = str_repeat('A', $k)."Σ\u{2B0}";
    $picked[] = str_repeat('1', $k)."\u{2B0}Σ";
    $picked[] = 'A'.str_repeat("\u{301}", $k).'Σ';
    $picked[] = str_repeat('A', $k).'Σ'.str_repeat("\u{301}", 3).'a';
}
foreach ([62, 63, 64] as $k) {
    $picked[] = str_repeat("\u{1E00}", $k)."Σ\u{2B0}";
    $picked[] = str_repeat("\u{10400}", $k)."Σ\u{2B0}";
    $picked[] = str_repeat('A', $k)."Σ\u{345}";
    $picked[] = str_repeat('1', $k)."\u{345}Σ";
    $picked[] = str_repeat('A', $k).'Σ ';
    $picked[] = str_repeat('A', $k).'Σa';
}
foreach (['İA', 'BA', 'İİA', 'BBA'] as $head) {
    $picked[] = $head.str_repeat("\u{301}", 64).'Σ';
}

$seed = 2463534242;
$count = 300;

// The pools, as code points.
$letters = [
    [0x41, 0x5A, 0x61, 0x7A],          // ASCII
    [0x391, 0x3A9, 0xC0, 0xE9],        // 2 bytes: Greek, Latin-1
    [0x1E00, 0x1E01, 0x1E9E, 0x2C00],  // 3 bytes
    [0x10400, 0x10428, 0x1E900, 0x1E922], // 4 bytes
];
$uncased = [0x31, 0x20, 0x2D, 0x4E2D, 0x1F600];
$ignorable = [0x2B0, 0x301, 0xAD, 0x2019, 0x2E, 0x345];
$edges = [63, 64, 65, 66, 127, 128, 129, 130];

$state = $seed;
$next = static function (int $n) use (&$state): int {
    $state ^= ($state << 13) & 0xFFFFFFFF;
    $state ^= $state >> 17;
    $state ^= ($state << 5) & 0xFFFFFFFF;

    return $state % $n;
};
$any = static function () use ($next, $letters, $uncased, $ignorable): int {
    $r = $next(100);
    if ($r < 60) {
        $pool = $letters[$next(4)];

        return $pool[$next(4)];
    }
    if ($r < 72) {
        return $uncased[$next(count($uncased))];
    }
    if ($r < 88) {
        return $ignorable[$next(count($ignorable))];
    }

    return $r < 94 ? 0x130 : 0x3A3;
};

$generated = [];
for ($i = 0; $i < $count; $i++) {
    $length = 60 + $next(141);
    $edge = $edges[$next(count($edges))];
    if ($edge >= $length) {
        $length = $edge + 1 + $next(8);
    }
    $cps = [];
    for ($p = 0; $p < $length; $p++) {
        $cps[] = $any();
    }
    $kind = $next(4);
    if ($kind === 1) {
        // a run of case-ignorables before the sigma, up to past the previous chunk
        $run = $next(70);
        for ($j = 1; $j <= $run && $edge - $j >= 0; $j++) {
            $cps[$edge - $j] = $ignorable[$next(count($ignorable))];
        }
    } elseif ($kind === 2) {
        // a run of case-ignorables after it
        $run = $next(8);
        for ($j = 1; $j <= $run && $edge + $j < $length; $j++) {
            $cps[$edge + $j] = $ignorable[$next(count($ignorable))];
        }
    } elseif ($kind === 3) {
        // U+0130 before the edge, which lowers to two code points
        $at = $next($edge);
        $cps[$at] = 0x130;
    }
    $cps[$edge] = 0x3A3;
    $generated[] = implode('', array_map(static fn (int $c): string => mb_chr($c, 'UTF-8'), $cps));
}

return ['picked' => $picked, 'seed' => $seed, 'generated' => $generated];
