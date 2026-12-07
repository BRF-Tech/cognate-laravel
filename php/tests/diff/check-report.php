<?php

declare(strict_types=1);

/*
 * Checks a `cognate.diff/1` report in CI.
 *
 *   php php/tests/diff/check-report.php pass <diff.json>   no differences, nothing unstable, every
 *                                                           request replayed (but the ones whose
 *                                                           test set a secret config key or a
 *                                                           path outside the app), the test's
 *                                                           config carried (X-Cognate-Replay-Config, the
 *                                                           app's paths as tokens), noise was
 *                                                           filtered
 *   php php/tests/diff/check-report.php fail <diff.json>   the broken candidate was caught: the
 *                                                           note title differs in the JSON
 *                                                           response and in the database
 */

[$script, $expect, $file] = $argv + [null, null, null];
$report = is_string($file) && is_file($file) ? json_decode((string) file_get_contents($file), true) : null;
if (! in_array($expect, ['pass', 'fail'], true) || ! is_array($report)) {
    fwrite(STDERR, "usage: php php/tests/diff/check-report.php pass|fail <diff.json>\n");
    exit(2);
}

$failures = 0;
$check = static function (bool $ok, string $what) use (&$failures): void {
    fwrite(STDOUT, ($ok ? 'ok   ' : 'FAIL ').$what."\n");
    if (! $ok) {
        $failures++;
    }
};
$s = $report['summary'];
fwrite(STDOUT, json_encode($s, JSON_UNESCAPED_SLASHES)."\n");

$check(($report['schema'] ?? null) === 'cognate.diff/1', 'schema is cognate.diff/1');
$check($s['requests'] >= 12, 'at least 12 requests in the report');
// One test sets a secret config key before its request: the recording names the key, never its
// value, and that request isn't replayed.
$secretSkips = 0;
$pathSkips = 0;
$demo = [];
$drafts = [];
foreach ($report['requests'] as $request) {
    if (($request['outcome'] ?? null) === 'skipped' && str_contains((string) ($request['reason'] ?? ''), 'secret config keys')) {
        $secretSkips++;
    }
    // Another sets a config key to a path outside the app: recorded by name only, not replayed.
    if (($request['outcome'] ?? null) === 'skipped' && str_contains((string) ($request['reason'] ?? ''), 'absolute paths outside the app (view.compiled)')) {
        $pathSkips++;
    }
    if (($request['uri'] ?? null) === '/demo' && ($request['outcome'] ?? null) !== 'skipped') {
        $demo[] = [$request['recorded_status'] ?? null, $request['targets']['primary']['status'] ?? null];
    }
    if (($request['uri'] ?? null) === '/note-drafts/disk') {
        $drafts[] = [$request['recorded_status'] ?? null, $request['targets']['primary']['status'] ?? null];
    }
}
$check($secretSkips === 1, 'the request whose test set a secret config key is not replayed');
$check($pathSkips === 1, 'the request whose test set a config key to a path outside the app is not replayed');
$check($s['skipped'] === $secretSkips + $pathSkips && $s['errors'] === 0, 'every other request was replayed');
$check($demo === [[404, 404], [200, 200]], 'X-Cognate-Replay-Config: the demo page answers 200 only where the test changed app.env ('.json_encode($demo).')');
// The test pointed the local disk into storage_path(): each target gets its own storage path
// (`{storage_path}`), so the primary's root is in its own storage, as the test's was.
$check($drafts === [[200, 200]], 'X-Cognate-Replay-Config: a storage path takes each target\'s own storage directory ('.json_encode($drafts).')');
$recorded = (string) @file_get_contents(($report['recording']['dir'] ?? '').'/requests.jsonl');
$check($recorded !== '' && ! str_contains($recorded, 'fixture-value-never-recorded') && str_contains($recorded, '"secret":["services.billing.secret"]'), 'the recording names the secret config key, never its value');
$lines = array_values(array_filter(array_map(static fn (string $l): mixed => json_decode($l, true), explode("\n", $recorded)), 'is_array'));
$configOf = static function (string $uri, string $testSuffix) use ($lines): mixed {
    foreach ($lines as $line) {
        if (($line['type'] ?? null) === 'request' && ($line['uri'] ?? null) === $uri && str_ends_with((string) ($line['test'] ?? ''), $testSuffix)) {
            return $line['config'] ?? 'none';
        }
    }

    return 'no such request';
};
// A deferred provider (tests/Support) merges its config after the app booted: no test's change.
$check($configOf('/note-exports/settings', 'test_a_deferred_provider_the_test_loaded_is_no_config_change') === 'none', 'a deferred provider\'s config, merged after the app booted, is not recorded as the test\'s change');
$drafted = $configOf('/note-drafts/disk', 'test_a_storage_path_in_the_config_is_each_copys_own');
$check($drafted === ['set' => ['filesystems.disks.local.root' => '{storage_path}/app/drafts']], 'the recording carries a storage path as {storage_path}, and nothing else ('.json_encode($drafted).')');
$outside = $configOf('/note-exports/settings', 'test_a_path_outside_the_app_is_recorded_by_name_only');
$check($outside === ['paths' => ['view.compiled']] && ! str_contains($recorded, 'notes-fixture-views'), 'the recording names a config key set to a path outside the app, never the path ('.json_encode($outside).')');
$check($s['unstable'] === 0, 'no unstable request');
$check($report['fidelity']['status_matches'] === $report['fidelity']['compared'], 'the primary reproduced every recorded status');
$check($s['noise_filtered'] > 0 && $s['noise_fields'] > 0, 'the noise baseline filtered the random fields');

if ($expect === 'pass') {
    $check($s['outcome'] === 'pass' && $s['differences'] === 0 && $s['failed'] === 0, 'an unmodified candidate has zero differences');
} else {
    $paths = [];
    foreach ($report['requests'] as $request) {
        foreach ($request['differences'] ?? [] as $difference) {
            $paths[] = $difference['path'];
        }
    }
    $check($s['outcome'] === 'fail' && $s['failed'] > 0, 'the broken candidate fails');
    $check(in_array('body/json/data/title', $paths, true), 'the response difference is reported (body/json/data/title)');
    $check((bool) preg_grep('#^db/notes/inserted/\+\d+/title$#', $paths), 'the database difference is reported (db/notes/inserted/+N/title)');
}

exit($failures === 0 ? 0 : 1);
