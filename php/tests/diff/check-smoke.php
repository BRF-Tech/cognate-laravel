<?php

declare(strict_types=1);

/*
 * Checks the smoke requests `cognate-diff smoke` added to the fixture's recording, in CI.
 *
 *   php php/tests/diff/check-smoke.php <recording-dir>
 *
 * The fixture's tests never reach these routes, so smoke requests must, as a guest and as the
 * web guard's user:
 *  - `/`, `/notes/{note}/raw` (the key of the note the fixture's seeder makes) and
 *    `/notes/{record}/card`, a page that binds `{record}` through its resource (that note's title);
 *  - `/note-lookup/{id}` and `/note-titles/{title}/length`, whose parameters the actions look up
 *    themselves (`Note::findOrFail($id)`, a `where('title', ..)` in the method the action calls);
 *  - `POST /note-tags` (a form request) and `PUT /api/notes/{note}/title` (an inline validate()):
 *    once without input, which the validator rejects, then with input built from its rules;
 *  - the local disk's upload and serve routes (`PUT`, then `GET storage/{path}`), through signed
 *    URLs, the read finding the file the upload wrote; the file is gone from the copy afterwards.
 * No smoke request may go to a route a test reached; each is recorded like a test's (a snapshot,
 * the response), marked `source: smoke`; and every one ran on the same database snapshot, the
 * seeded one: the writes of the two validated requests were rolled back.
 */

[$script, $dir] = $argv + [null, null];
if (! is_string($dir) || ! is_file($dir.'/manifest.json')) {
    fwrite(STDERR, "usage: php php/tests/diff/check-smoke.php <recording-dir>\n");
    exit(2);
}

$failures = 0;
$check = static function (bool $ok, string $what) use (&$failures): void {
    fwrite(STDOUT, ($ok ? 'ok   ' : 'FAIL ').$what."\n");
    if (! $ok) {
        $failures++;
    }
};

$manifest = json_decode((string) file_get_contents($dir.'/manifest.json'), true);
$smoke = $manifest['smoke'] ?? null;
$check(is_array($smoke), 'the manifest has a smoke section');
$smoke = is_array($smoke) ? $smoke : [];
fwrite(STDOUT, json_encode(['routes' => $smoke['routes'] ?? null, 'identities' => $smoke['identities'] ?? null, 'seed' => $smoke['seed'] ?? null], JSON_UNESCAPED_SLASHES)."\n");
$check(($smoke['identities'][0] ?? null) === 'guest', 'the first identity is a guest');
$check(($smoke['isolation']['MAIL_MAILER'] ?? null) === 'array' && ($smoke['isolation']['QUEUE_CONNECTION'] ?? null) === 'sync', 'mail and queues were isolated');

$tested = [];
$lines = [];
foreach (file($dir.'/requests.jsonl', FILE_IGNORE_NEW_LINES) ?: [] as $line) {
    $r = json_decode($line, true);
    if (! is_array($r) || ($r['type'] ?? null) !== 'request') {
        continue;
    }
    if (($r['source'] ?? null) === 'smoke') {
        $lines[] = $r;
    } else {
        $method = strtoupper((string) $r['method']);
        $tested[($method === 'HEAD' ? 'GET' : $method).' '.trim((string) ($r['response']['route']['uri'] ?? ''), '/')] = true;
    }
}
$check($lines !== [], 'smoke requests were recorded');
$by = [];
$snapshots = [];
$methods = [];
foreach ($lines as $r) {
    $route = trim((string) ($r['response']['route']['uri'] ?? ''), '/');
    $key = strtoupper((string) $r['method']).' '.$route;
    $methods[strtoupper((string) $r['method'])] = true;
    $check(! isset($tested[$key]), 'smoke request '.$r['seq'].' goes to a route no test reached ('.$key.')');
    $check(is_string($r['snapshot'] ?? null) && isset($r['response']['status']), 'smoke request '.$r['seq'].' has a snapshot and a response');
    $snapshots[(string) ($r['snapshot'] ?? '')] = true;
    $body = $r['body'] ?? null;
    $by[$key][] = ($r['auth']['guard'] ?? 'guest').' '.($r['response']['status'] ?? '?').($body !== null ? ' '.($body['kind'] ?? '?').':'.($body['text'] ?? '(bytes)') : '').(str_contains((string) ($r['test'] ?? ''), '(input from the validation rules)') ? ' input' : '');
    if ($key === 'GET /' || $key === 'GET ') {
        $by['GET /'][] = 'uri '.($r['uri'] ?? '?');
    }
}
fwrite(STDOUT, json_encode($by, JSON_UNESCAPED_SLASHES | JSON_PRETTY_PRINT)."\n");
$uris = static function (string $route) use ($lines): array {
    $out = [];
    foreach ($lines as $r) {
        if (trim((string) ($r['response']['route']['uri'] ?? ''), '/') === $route) {
            $out[] = strtoupper((string) $r['method']).' '.strtok((string) ($r['uri'] ?? ''), '?');
        }
    }

    return array_values(array_unique($out));
};
$check(in_array('guest 200', $by['GET '] ?? [], true), 'a guest GET / was recorded with 200');
// The fixture's seeder makes a user and a note; {note} takes the note's key.
$check(($smoke['seed']['ok'] ?? null) === true, 'the seeders ran in the work copy');
$check(($by['GET notes/{note}/raw'] ?? null) === ['guest 200', 'web 200'] && $uris('notes/{note}/raw') === ['GET /notes/1/raw'], 'a route with a parameter got smoke requests with the seeded note\'s key, as a guest and as the web guard\'s user ('.json_encode($by['GET notes/{note}/raw'] ?? null).')');
// A page that binds {record} through its resource: the resource's model, by its record route
// key (the note's title, so the value is URL-encoded).
$check(($by['GET notes/{record}/card'] ?? null) === ['guest 200', 'web 200'] && $uris('notes/{record}/card') === ['GET /notes/Seeded%20note/card'], 'a resource page\'s {record} got the seeded note by the resource\'s record route key ('.json_encode($uris('notes/{record}/card')).')');
// Plain parameters the actions look up themselves.
$check(($by['GET note-lookup/{id}'] ?? null) === ['guest 200', 'web 200'] && $uris('note-lookup/{id}') === ['GET /note-lookup/1'], 'a plain {id} the action passes to Note::findOrFail() got the note\'s key ('.json_encode($uris('note-lookup/{id}')).')');
$check(($by['GET note-titles/{title}/length'] ?? null) === ['guest 200', 'web 200'] && $uris('note-titles/{title}/length') === ['GET /note-titles/Seeded%20note/length'], 'a plain {title} looked up by where(\'title\') in the method the action hands it to got the note\'s title ('.json_encode($uris('note-titles/{title}/length')).')');
// Validated routes: first without input (rejected), then with input built from the rules.
$check(($by['POST note-tags'] ?? null) === [
    'guest 302',
    'guest 201 form:note_id=1&label=smokexx&tone=calm&pinned=1 input',
    'web 302',
    'web 201 form:note_id=1&label=smokexx&tone=calm&pinned=1 input',
], 'a form request\'s rules gave the POST a form body it accepts ('.json_encode($by['POST note-tags'] ?? null).')');
$check(($by['PUT api/notes/{note}/title'] ?? null) === [
    'guest 422',
    'guest 200 json:{"title":"smoke","author_id":1} input',
    'web 422',
    'web 200 json:{"title":"smoke","author_id":1} input',
], 'an inline validate()\'s rules gave the PUT a JSON body it accepts ('.json_encode($by['PUT api/notes/{note}/title'] ?? null).')');
// The local disk (Laravel's `serve` option): the upload through a signed upload URL, then the
// read of the file it wrote, through a signed URL.
$check(($by['PUT storage/{path}'] ?? null) === ['guest 204 raw:cognate-diff smoke file'."\n", 'web 204 raw:cognate-diff smoke file'."\n"], 'the disk\'s upload route got a signed upload ('.json_encode($by['PUT storage/{path}'] ?? null).')');
$check(($by['GET storage/{path}'] ?? null) === ['guest 200', 'web 200'], 'the disk\'s serve route read the uploaded file through a signed URL ('.json_encode($by['GET storage/{path}'] ?? null).')');
$order = [];
foreach ($lines as $r) {
    if (($r['response']['route']['uri'] ?? null) === 'storage/{path}') {
        $order[] = strtoupper((string) $r['method']);
    }
}
$check($order === ['PUT', 'PUT', 'GET', 'GET'], 'the upload came before the read ('.json_encode($order).')');
$check(! file_exists(dirname($dir).'/app/storage/app/private/cognate-smoke'), 'the uploaded file was removed from the copy');
$check(isset($methods['POST'], $methods['PUT']), 'non-GET routes got smoke requests');
$check(count($snapshots) === 1, 'every smoke request ran on the seeded database: the writes were rolled back ('.count($snapshots).' snapshots)');
$mine = array_values(array_filter((array) ($smoke['errors'] ?? []), static fn ($e): bool => (bool) preg_match('#notes/\{record\}/card|note-lookup|note-titles|note-tags|api/notes/\{note\}/title|storage/\{path\}#', (string) $e)));
$check($mine === [], 'no smoke error for these routes ('.json_encode($mine).')');
$rollback = array_values(array_filter((array) ($smoke['requests'] ?? []), static fn ($r): bool => isset($r['rollback']) || isset($r['error'])));
$check($rollback === [], 'no smoke request failed to run or to roll back ('.json_encode($rollback).')');

fwrite(STDOUT, $failures === 0 ? "smoke: all checks passed\n" : "smoke: {$failures} check(s) failed\n");
exit($failures === 0 ? 0 : 1);
