<?php

/*
 * The partner courier-jobs.php runs with PHP's own server: it answers with the request it got, so
 * that the row a job writes holds what Laravel's HTTP client put on the wire. The Go test
 * (crates/cognate-go-gen/tests/courier-tests) has the same server in Go.
 */

$path = parse_url($_SERVER['REQUEST_URI'], PHP_URL_PATH);
$headers = [];
foreach (getallheaders() as $name => $value) {
    if (strcasecmp($name, 'Host') !== 0) {
        $headers[] = strtolower($name).': '.$value;
    }
}
sort($headers);
$location = match ($path) {
    '/moved', '/kept' => '/ok',
    '/loop' => '/loop',
    '/away' => 'ftp://files.test/a list',
    '/astray' => 'http:///nowhere',
    '/self' => '',
    '/moved-relative' => 'there/../ok?from=here#part',
    default => null,
};
if ($location !== null) {
    header('Location: '.$location, true, $path === '/kept' ? 307 : 302);

    return;
}
[$encoding, $encoded] = match ($path) {
    '/gzip' => ['gzip', gzencode('packed')],
    '/deflate' => ['deflate', gzcompress('packed')],
    '/raw-deflate' => ['deflate', gzdeflate('packed')],
    '/broken-gzip' => ['gzip', 'not packed'],
    '/odd', '/odd-busy' => ['odd', 'packed'],
    '/odd-empty' => ['odd', ''],
    default => [null, null],
};
if ($encoding !== null) {
    http_response_code($path === '/odd-busy' ? 503 : 200);
    header('Content-Type: text/plain');
    header('Content-Encoding: '.$encoding);
    header('Content-Length: '.strlen($encoded));
    echo $encoded;

    return;
}
http_response_code(match ($path) {
    '/created' => 201,
    '/busy' => 503,
    default => 200,
});
header('Content-Type: text/plain');
echo $_SERVER['REQUEST_METHOD'].' '.$_SERVER['REQUEST_URI']."\n".implode("\n", $headers)."\n\n".file_get_contents('php://input');
