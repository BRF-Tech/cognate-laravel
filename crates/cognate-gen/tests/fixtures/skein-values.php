<?php

declare(strict_types=1);

/*
 * Writes skein-values.json: what Laravel answers the routes-app fixture's `SkeinController` (counted
 * loops, a foreach over an array, keyed collections, value objects, exceptions used as values,
 * sprintf() and app($class)), and the rows each request leaves. Run it from a Laravel app's directory
 * (one with vendor/), with APP_DEBUG=false and APP_KEY set:
 *
 *   php crates/cognate-gen/tests/fixtures/skein-values.php > crates/cognate-gen/tests/fixtures/skein-values.json
 *
 * Laravel 12 and 13 write the same cases. The tests of the generated routes-app read them on both
 * targets (crates/cognate-gen/tests/app-tests, crates/cognate-go-gen/tests/app-tests), over the rows
 * of skein-values-rows.json before each case.
 */

use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Route;

$root = getcwd();
require $root.'/vendor/autoload.php';
$fixture = __DIR__.'/routes-app/app/';
spl_autoload_register(function (string $class) use ($fixture): void {
    if (preg_match('/^App\\\\(Weaving\\\\.+|Models\\\\Skein|Http\\\\Controllers\\\\SkeinController|Providers\\\\DockServiceProvider)$/', $class)) {
        $file = $fixture.'app/'.str_replace('\\', '/', substr($class, 4)).'.php';
        if (is_file($file)) {
            require $file;
        }
    }
}, prepend: true);

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
config([
    'weaving' => require $fixture.'config/weaving.php',
    'database.default' => 'skeins',
    'database.connections.skeins' => ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => ''],
]);
$app->register(App\Providers\DockServiceProvider::class);
$setup = json_decode(file_get_contents(__DIR__.'/skein-values-rows.json'), true, flags: JSON_THROW_ON_ERROR);
foreach ($setup['create'] as $sql) {
    DB::statement($sql);
}

// The fixture's own route lines.
$routes = file_get_contents($fixture.'routes/plain.php');
eval(substr($routes, strpos($routes, 'Route::middleware(\'api\')->controller(\App\Http\Controllers\SkeinController::class)')));
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);

const FORM = 'application/x-www-form-urlencoded';
const JSON = 'application/json';
const PARTS = 'multipart/form-data; boundary=X';
$cases = [];
$ask = function (string $method, string $path, string $type, string $sent) use (&$cases, $kernel, $setup): void {
    foreach ($setup['reset'] as $sql) {
        DB::statement($sql);
    }
    $fields = [];
    if ($type === FORM) {
        parse_str($sent, $fields);
    } elseif ($type === PARTS) {
        // PHP reads a multipart field's name as a form's.
        preg_match_all('/name="([^"]*)"\r\n\r\n(.*?)\r\n--X/s', $sent, $parts, PREG_SET_ORDER);
        parse_str(implode('&', array_map(fn (array $part): string => urlencode($part[1]).'='.urlencode($part[2]), $parts)), $fields);
    }
    $request = Illuminate\Http\Request::create($path, $method, $fields, server: ['HTTP_ACCEPT' => JSON, 'CONTENT_TYPE' => $type], content: $sent);
    $response = $kernel->handle($request);
    $kernel->terminate($request, $response);
    $cases[] = ['method' => $method, 'path' => $path, 'type' => $type, 'sent' => $sent, 'status' => $response->getStatusCode(), 'body' => $response->getContent(), 'rows' => DB::scalar($setup['rows'])];
};

// The counter from no turn to three, a code taken once, taken every time, and a refused body.
foreach (['stem=new&count=0', 'stem=new&count=1', 'stem=new&count=3', 'stem=new&count=-2', 'stem=old&count=1', 'stem=old&count=3', 'stem=full&count=2', 'count=2'] as $sent) {
    $ask('POST', '/api/skeins', FORM, $sent);
}
foreach ([0, 1, 3, 8, 9, 12, 20] as $limit) {
    $ask('POST', '/api/skeins/walk', JSON, "{\"limit\":$limit}");
}
foreach ([[1, 2], [5, -9], [PHP_INT_MAX, 0], [PHP_INT_MAX - 3, 1], [PHP_INT_MAX - 2, 1], [PHP_INT_MIN, -1]] as [$from, $step]) {
    $ask('POST', '/api/skeins/reach', JSON, "{\"from\":$from,\"step\":$step}");
}
foreach (['["a","skip","b"]', '{"x":1,"7":"y","07":2,"k":"stop","z":3}', '[]', '{}', '[true,false,null,1.5,-0.0,1e25]', '["a",[1]]', '"text"'] as $sizes) {
    $ask('POST', '/api/skeins/tally', JSON, "{\"sizes\":$sizes}");
}
$ask('POST', '/api/skeins/tally', FORM, 'sizes[]=a&sizes[b]=2&sizes[5]=c');
foreach ([1, 2, 3, 4] as $bobbin) {
    $ask('POST', '/api/skeins/sort', JSON, "{\"bobbin\":$bobbin}");
}
foreach (['fine', 'frayed', 'short', 'odd'] as $code) {
    $ask('POST', '/api/skeins/tie', JSON, "{\"code\":\"$code\"}");
}
foreach ([0, 1, 7, 42, 99999, 123456, 2147483648, 4294967295, 4294967296, -42] as $part) {
    $ask('POST', '/api/skeins/weave/plain/flat', JSON, "{\"part\":$part,\"bobbin\":1}");
}
foreach (['twill/reef' => 1, 'plain/reef' => 3, 'plain/flat' => 2, 'plain/none' => 1, 'plain/away' => 1, 'satin/flat' => 1, 'Plain/flat' => 1, 'twill/flat' => 4] as $path => $bobbin) {
    $ask('POST', "/api/skeins/weave/$path", JSON, "{\"part\":5,\"bobbin\":$bobbin}");
}
foreach (['flat', 'reef', 'none', 'away', 'book', 'gone'] as $zone) {
    $ask('GET', "/api/skeins/knot/$zone", JSON, '');
}
// PHP's one array type, by the names a query, a form and a multipart form send.
$names = [
    'sizes[]=a&sizes[b]=2', 'sizes[b]=2&sizes[]=a', 'sizes[]=a&sizes[b]=2&sizes[]=c&sizes[b]=3', 'sizes[5]=x&sizes[]=y&sizes[-9]=n&sizes[]=z',
    'sizes[-9]=n&sizes[]=z', 'sizes[0]=a&sizes[1]=b', 'sizes[1]=b&sizes[0]=a', 'sizes[07]=a&sizes[]=b', 'sizes[b][]=1&sizes[b][k]=2&sizes[b][]=3',
    'sizes[][x]=1&sizes[][y]=2&sizes[0][z]=3', 'sizes[]=a&sizes=t&sizes[]=b', 'sizes=t&sizes[b]=1&sizes[]=2', 'sizes=t', 'sizes[a.b+c]=1&a.b=x', 'sizes[]=1&a+b=2',
    '+sizes[]=1&a_b=1&a.b=2', 'sizes[]=1&a[b=4', 'sizes[x=1', 'sizes[a][b=1&sizes[a]x=2&sizes[c]x[d]=3', 'sizes[+]=1&sizes[]=2', 'sizes[]&sizes[k]',
    'sizes[9223372036854775807]=a&sizes[]=b', '&&sizes[]=1&=x&[k]=2', 'sizes[]=+a+&sizes[n]=&sizes[m]=0', 'sizes[]=1&sizes%5B%5D=2&sizes%5Bk%5D=%C3%A7', 'sizes%00x[]=1',
];
foreach ($names as $sent) {
    $ask('GET', "/api/skeins/sift?$sent", FORM, '');
    $ask('POST', '/api/skeins/sift', FORM, $sent);
    $sent = implode('', array_map(function (string $pair): string {
        [$name, $value] = explode('=', $pair.'=');

        return "--X\r\nContent-Disposition: form-data; name=\"".urldecode($name)."\"\r\n\r\n".urldecode($value)."\r\n";
    }, array_filter(explode('&', $sent), fn (string $pair): bool => ! str_contains($pair, '%00'))));
    $ask('POST', '/api/skeins/sift', PARTS, $sent."--X--\r\n");
}
foreach (['sizes[]=100%&sizes[]=%zz&sizes[k]=a%2Bb+c%2', 'sizes[]=%26%3D&sizes[%5D]=1&sizes[%3D]=2'] as $sent) {
    $ask('POST', '/api/skeins/sift', FORM, $sent);
}
// The query's names beside the body's: the body's come first, and the query's fill in.
foreach ([
    ['sizes[]=q&a.b=z', 'sizes[k]=1'], ['sizes[]=a&sizes[b]=2', 'sizes[b]=2'], ['sizes[b]=2', 'sizes[]=a&sizes[b]=2'], ['sizes[]=a&sizes[b]=2', 'sizes[]=a&sizes[b]=2'],
    ['sizes[]=a&sizes[b]=2', 'a.b=1'], ['sizes[b]=2', ''],
] as [$query, $sent]) {
    $ask('POST', "/api/skeins/sift?$query", FORM, $sent);
}
foreach (['{"0":"a","1":"b"}', '{"1":"a","0":"b"}', '{"b":1,"0":2,"5":3}', '[{"0":1,"1":2},{"x":[]},{}]', '{"":1," k ":" v "}', '{"07":1,"7":2}'] as $sizes) {
    $ask('POST', '/api/skeins/sift', JSON, "{\"sizes\":$sizes}");
}
$ask('POST', '/api/skeins/sift?sizes[]=a&sizes[b]=2&a.b=1', JSON, '{"sizes":{"b":"2"}}');
$ask('POST', '/api/skeins/sift?sizes[]=a&sizes[b]=2&a.b=1', JSON, '{"other":1}');
// Integers up to their end and past it: PHP goes on with a float.
foreach ([
    1 => [[7, 3], [PHP_INT_MAX, 0], [PHP_INT_MAX, 1], [PHP_INT_MIN, -1], [PHP_INT_MIN, PHP_INT_MAX]],
    2 => [[7, 3], [0, PHP_INT_MIN], [-1, PHP_INT_MIN], [PHP_INT_MIN, 1], [-2, PHP_INT_MAX]],
    3 => [[7, -3], [PHP_INT_MIN, -1], [-1, PHP_INT_MIN], [PHP_INT_MIN, 1], [3037000500, 3037000500], [4294967296, -2147483648], [PHP_INT_MAX, 0]],
    4 => [[7, 0], [PHP_INT_MAX - 1, 0], [PHP_INT_MAX, 0]],
    5 => [[-7, 0], [PHP_INT_MIN + 1, 0], [PHP_INT_MIN, 0]],
    6 => [[7, 3], [PHP_INT_MAX, PHP_INT_MAX]],
    7 => [[7, 3], [0, PHP_INT_MIN]],
] as $kind => $pairs) {
    foreach ($pairs as [$from, $by]) {
        $ask('POST', '/api/skeins/spread', JSON, "{\"kind\":$kind,\"from\":$from,\"by\":$by}");
    }
}
foreach ([1 => [3, PHP_INT_MAX], 2 => [3, PHP_INT_MIN], 3 => [2, 0, PHP_INT_MAX], 4 => [-2, PHP_INT_MIN]] as $kind => $all) {
    foreach ($all as $by) {
        $ask('POST', '/api/skeins/load/5', JSON, "{\"kind\":$kind,\"by\":$by}");
    }
}
// A value the request sends, as text: an array is a warning, which Laravel raises.
$words = ['"a"', '" a "', '""', 'null', 'false', 'true', '7', '1.5', '-0.0', '[]', '{}', '["a"]', '{"k":"v"}', '[["a"],{"k":[]}]'];
foreach ([1, 2, 3, 4, 5, 8, 9] as $kind) {
    foreach ($words as $word) {
        $ask('POST', '/api/skeins/spell', JSON, "{\"kind\":$kind,\"word\":$word}");
    }
    $ask('POST', '/api/skeins/spell', JSON, "{\"kind\":$kind}");
    foreach (['word[]=a', 'word[k][]=a', 'word='] as $sent) {
        $ask('POST', '/api/skeins/spell', FORM, "kind=$kind&$sent");
    }
    $ask('GET', "/api/skeins/spell?kind=$kind&word[]=a", FORM, '');
}
foreach ([6, 7] as $kind) {
    foreach (['', '&word=a', '&word=+a+', '&word=', '&word[]=a', '&word[k][]=a', '&word[]', '&word[a=1', '&word=a&word[]=b', '&word[]=a&word=b'] as $query) {
        $ask('GET', "/api/skeins/spell?kind=$kind$query", FORM, '');
    }
    $ask('POST', "/api/skeins/spell?word[]=a", JSON, "{\"kind\":$kind,\"word\":\"b\"}");
}
foreach (['"a"', '["a"]'] as $word) {
    $ask('POST', '/api/skeins/hush', JSON, "{\"word\":$word}");
}

echo json_encode($cases, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
