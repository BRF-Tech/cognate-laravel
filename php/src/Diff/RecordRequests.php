<?php

declare(strict_types=1);

namespace Cognate\Diff;

use Closure;
use Throwable;

/**
 * Records every HTTP request the app handles, with what a replay needs, as JSON Lines.
 *
 * Off unless the environment variable COGNATE_DIFF_RECORD names a directory; then
 * DiffServiceProvider puts this middleware first in the global stack. `cognate-diff record`
 * sets the variable while it runs the app's test suite in an isolated copy of the app.
 *
 * For each request it writes one line to `<dir>/requests.jsonl`: the order, the test, method,
 * URI and host, the headers and cookies as the app received them, the body as replayable
 * bytes (multipart bodies go to `<dir>/blobs/<sha256>`, with each file's name and hash in the
 * line), the authenticated user (guard, id, class), the app's clock, the config keys the test
 * changed since the app booted (`config`; secret keys by name only, the app's own paths as
 * tokens), the database snapshot taken right before the request
 * (`<dir>/snapshots/<sha256>.json`), the recorded response with the exception it carries when
 * the app's handler rendered one, and the HTTP client calls the request made with what answered
 * them (`http_client`: method, URL, status, headers and body, or `connection_failed`), which a
 * replay answers them with.
 *
 * Nothing is masked: passwords, tokens and `_token` fields are needed to replay the request.
 * The recording therefore holds whatever the tests send. It stays on the machine that made it.
 *
 * A failure inside the recorder never fails the test: the line then carries `recorder_error`.
 */
final class RecordRequests
{
    public const ENV = 'COGNATE_DIFF_RECORD';

    public const SCHEMA = 'cognate.diff-recording/1';

    /** Headers that are not replayed as recorded: computed by the client, or proxy-only. */
    private const SKIPPED_HEADERS = ['host', 'content-length', 'cookie', 'php-auth-user', 'php-auth-pw', 'php-auth-digest', 'transfer-encoding', 'connection'];

    private static ?string $lastTest = null;

    /**
     * The leaves of the config the app booted with (DiffServiceProvider, after every provider
     * booted), by dot key.
     *
     * @var array<string, mixed>|null
     */
    private static ?array $bootConfig = null;

    /**
     * The keys of the baseline that only the app's deferred providers set (a fresh copy of the
     * app with them loaded, see deferredConfig): absent from a test's config when the test never
     * loaded that provider, which is not a change.
     *
     * @var array<string, true>
     */
    private static array $deferredKeys = [];

    /**
     * The spellings of the app's storage path and base path (as Laravel gives them, and their
     * realpath), which config values are recorded relative to.
     *
     * @var array{storage: list<string>, base: list<string>}
     */
    private static array $appPaths = ['storage' => [], 'base' => []];

    /**
     * The deferred providers' config, per base path, computed once per process.
     *
     * @var array<string, array{0: array<string, mixed>, 1: string|null}>
     */
    private static array $deferredConfig = [];

    /** Why the deferred providers' config couldn't be read (the baseline then lacks it). */
    private static ?string $baselineProblem = null;

    private static bool $contextWritten = false;

    /** The HTTP client calls of the request being recorded (`http_client`). */
    private static array $outgoing = [];

    /** The event dispatchers the HTTP client listeners are registered on. */
    private static ?\WeakMap $listening = null;

    public static function directoryFromEnvironment(): ?string
    {
        $dir = getenv(self::ENV);
        if (! is_string($dir) || $dir === '') {
            $dir = $_SERVER[self::ENV] ?? $_ENV[self::ENV] ?? null;
        }

        return is_string($dir) && $dir !== '' ? rtrim($dir, '/') : null;
    }

    /**
     * @param \Illuminate\Http\Request $request
     */
    public function handle($request, Closure $next): mixed
    {
        $dir = self::directoryFromEnvironment();
        if ($dir === null) {
            return $next($request);
        }

        $record = ['type' => 'request'];
        try {
            $record = $this->describe($request, $dir);
        } catch (Throwable $e) {
            $record['recorder_error'] = $e::class.': '.$e->getMessage();
        }

        $outer = self::$outgoing;
        self::$outgoing = [];
        try {
            self::listenToHttpClient();
        } catch (Throwable $e) {
            $record['recorder_error'] = ($record['recorder_error'] ?? '').' http client: '.$e::class.': '.$e->getMessage();
        }
        try {
            $response = $next($request);
        } catch (Throwable $e) {
            $record['response'] = ['exception' => self::describeThrowable($e)];
            self::takeOutgoing($record, $outer);
            self::append($dir, $record);

            throw $e;
        }

        try {
            $record['response'] = $this->response($request, $response);
        } catch (Throwable $e) {
            $record['recorder_error'] = ($record['recorder_error'] ?? '').' response: '.$e::class.': '.$e->getMessage();
        }
        self::takeOutgoing($record, $outer);
        self::append($dir, $record);

        return $response;
    }

    /**
     * Laravel's HTTP client fires `ResponseReceived` for every response it gets, faked
     * (`Http::fake()`) or real, and `ConnectionFailed` when there is none: each one is recorded
     * with the request being handled, so a replay answers the same calls the same way
     * (`X-Cognate-Replay-Http-Fakes`, see ActAs). Registered once per event dispatcher.
     */
    private static function listenToHttpClient(): void
    {
        if (! class_exists(\Illuminate\Http\Client\Events\ResponseReceived::class) || ! function_exists('app')) {
            return;
        }
        $events = app('events');
        self::$listening ??= new \WeakMap();
        if (isset(self::$listening[$events])) {
            return;
        }
        self::$listening[$events] = true;
        $events->listen(\Illuminate\Http\Client\Events\ResponseReceived::class, static function ($event): void {
            self::$outgoing[] = [
                'method' => strtoupper((string) $event->request->method()),
                'url' => (string) $event->request->url(),
                'request_headers' => self::headerLists((array) $event->request->headers()),
                'request_body' => self::bytes((string) $event->request->body()),
                'status' => (int) $event->response->status(),
                'headers' => self::headerLists((array) $event->response->headers()),
                'body' => self::bytes((string) $event->response->body()),
            ];
        });
        if (class_exists(\Illuminate\Http\Client\Events\ConnectionFailed::class)) {
            $events->listen(\Illuminate\Http\Client\Events\ConnectionFailed::class, static function ($event): void {
                self::$outgoing[] = [
                    'method' => strtoupper((string) $event->request->method()),
                    'url' => (string) $event->request->url(),
                    'connection_failed' => $event->exception->getMessage(),
                ];
            });
        }
    }

    /**
     * @param array<string, mixed> $headers
     * @return array<string, list<string>>|object
     */
    private static function headerLists(array $headers): array|object
    {
        $out = [];
        foreach ($headers as $name => $values) {
            $out[strtolower((string) $name)] = array_values(array_map('strval', (array) $values));
        }

        return $out === [] ? new \stdClass() : $out;
    }

    /**
     * Moves the HTTP client calls the request made into its record.
     *
     * @param array<string, mixed> $record
     * @param list<array<string, mixed>> $outer
     */
    private static function takeOutgoing(array &$record, array $outer): void
    {
        if (self::$outgoing !== []) {
            $record['http_client'] = self::$outgoing;
        }
        self::$outgoing = $outer;
    }

    /**
     * @param \Illuminate\Http\Request $request
     * @return array<string, mixed>
     */
    private function describe($request, string $dir): array
    {
        foreach (['snapshots', 'blobs'] as $sub) {
            if (! is_dir($dir.'/'.$sub)) {
                @mkdir($dir.'/'.$sub, 0777, true);
            }
        }
        $this->writeContext($dir);

        $test = TestContext::current();
        if ($test !== self::$lastTest) {
            self::$lastTest = $test;
            if (TestContext::$test === null) {
                TestContext::$requests = 0;
            }
        }
        TestContext::$requests++;

        $headers = [];
        foreach ($request->headers->all() as $name => $values) {
            $name = strtolower((string) $name);
            if (in_array($name, self::SKIPPED_HEADERS, true) || str_starts_with($name, 'x-cognate-')) {
                continue;
            }
            $headers[$name] = array_values(array_map('strval', array_filter((array) $values, static fn ($v): bool => $v !== null)));
        }

        $record = [
            'type' => 'request',
            'test' => $test,
            'test_file' => TestContext::$file,
            'test_seq' => TestContext::$requests,
            'method' => strtoupper($request->getMethod()),
            'uri' => $request->getRequestUri(),
            'host' => $request->getHttpHost(),
            'scheme' => $request->getScheme(),
            'headers' => $headers === [] ? new \stdClass() : $headers,
            'cookies' => self::cookies($request->cookies->all()),
            'body' => $this->body($request, $dir),
            'auth' => $this->identity(),
            'now' => $this->now(),
        ];
        if (TestContext::$source !== null) {
            $record['source'] = TestContext::$source;
        }
        if (self::$bootConfig !== null) {
            $changes = self::configChanges(self::$bootConfig, (array) app('config')->all(), self::$deferredKeys, self::$appPaths['storage'], self::$appPaths['base']);
            if ($changes !== []) {
                $record['config'] = $changes;
            }
        }
        if (self::$baselineProblem !== null) {
            $record['recorder_error'] = 'config baseline: '.self::$baselineProblem;
        }

        try {
            $snapshot = DatabaseSnapshot::capture(app('db')->connection(), $dir);
            $json = json_encode($snapshot, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR | JSON_PRESERVE_ZERO_FRACTION);
            $hash = hash('sha256', $json);
            $file = $dir.'/snapshots/'.$hash.'.json';
            if (! is_file($file)) {
                file_put_contents($file.'.tmp-'.getmypid(), $json);
                rename($file.'.tmp-'.getmypid(), $file);
            }
            $record['snapshot'] = $hash;
            $record['db_driver'] = $snapshot['driver'] ?? null;
        } catch (Throwable $e) {
            $record['snapshot'] = null;
            $record['snapshot_error'] = $e::class.': '.$e->getMessage();
        }

        return $record;
    }

    /**
     * @param \Illuminate\Http\Request $request
     * @return array<string, mixed>|null
     */
    private function body($request, string $dir): ?array
    {
        $contentType = (string) $request->headers->get('content-type', '');
        $files = $request->files->all();
        if ($files !== []) {
            $multipart = RequestBody::multipart($request->request->all(), $files);
            $hash = hash('sha256', $multipart['body']);
            if (! is_file($dir.'/blobs/'.$hash)) {
                file_put_contents($dir.'/blobs/'.$hash, $multipart['body']);
            }

            return ['kind' => 'multipart', 'content_type' => $multipart['content_type'], 'blob' => $hash, 'size' => strlen($multipart['body']), 'files' => $multipart['files']];
        }

        $content = $request->getContent();
        if (is_string($content) && $content !== '') {
            $kind = $request->isJson() ? 'json' : (str_starts_with(strtolower($contentType), 'application/x-www-form-urlencoded') ? 'form' : 'raw');

            return [
                'kind' => $kind,
                'content_type' => $contentType !== '' ? $contentType : null,
                ...self::bytes($content),
            ];
        }

        $fields = $request->request->all();
        if ($fields !== []) {
            $encoded = RequestBody::formEncode($fields);

            return ['kind' => 'form', 'content_type' => 'application/x-www-form-urlencoded', ...self::bytes($encoded)];
        }

        return null;
    }

    /**
     * @return array{text: string}|array{base64: string}
     */
    private static function bytes(string $content): array
    {
        return preg_match('//u', $content) === 1 ? ['text' => $content] : ['base64' => base64_encode($content)];
    }

    /**
     * @param array<string, mixed> $cookies
     */
    private static function cookies(array $cookies): object
    {
        $out = [];
        foreach (RequestBody::flatten($cookies) as [$name, $value]) {
            if (is_scalar($value)) {
                $out[$name] = (string) $value;
            }
        }

        return (object) $out;
    }

    /**
     * The user the request runs as: the default guard first, then any other guard that
     * already has a user (actingAs(), a login earlier in the same test). Only guards that
     * already exist are looked at, so no guard is created as a side effect.
     *
     * @return array<string, mixed>|null
     */
    private function identity(): ?array
    {
        $auth = app('auth');
        $default = (string) $auth->getDefaultDriver();
        try {
            $resolved = (fn (): array => $this->guards)->call($auth);
        } catch (Throwable) {
            $resolved = [];
        }
        $names = array_unique([$default, ...array_keys($resolved)]);
        foreach ($names as $name) {
            $guard = $resolved[$name] ?? null;
            if (! is_object($guard) || ! method_exists($guard, 'hasUser') || ! $guard->hasUser()) {
                continue;
            }
            $user = $guard->user();
            if (! is_object($user) || ! method_exists($user, 'getAuthIdentifier')) {
                continue;
            }

            return [
                'guard' => (string) $name,
                'id' => $user->getAuthIdentifier(),
                'class' => $user::class,
                'exists' => $user instanceof \Illuminate\Database\Eloquent\Model ? $user->exists : true,
                'default_guard' => $default,
            ];
        }

        return null;
    }

    private function now(): ?string
    {
        if (class_exists(\Illuminate\Support\Carbon::class)) {
            return \Illuminate\Support\Carbon::now()->format('Y-m-d\TH:i:s.uP');
        }

        return null;
    }

    /**
     * @param \Illuminate\Http\Request $request
     * @param mixed $response
     * @return array<string, mixed>
     */
    private function response($request, $response): array
    {
        $out = ['status' => null];
        if (is_object($response) && method_exists($response, 'getStatusCode')) {
            $out['status'] = $response->getStatusCode();
            $headers = [];
            foreach ($response->headers->all() as $name => $values) {
                $headers[strtolower((string) $name)] = array_values(array_map('strval', (array) $values));
            }
            $out['headers'] = $headers === [] ? new \stdClass() : $headers;
            $content = method_exists($response, 'getContent') ? $response->getContent() : false;
            if (is_string($content)) {
                $out['body'] = self::bytes($content);
            } else {
                $out['streamed'] = true;
            }
        }
        // The exception the app's handler rendered into this response (Laravel's routing
        // pipeline sets it on Illuminate\Http\Response and JsonResponse).
        $exception = is_object($response) && property_exists($response, 'exception') ? $response->exception : null;
        if ($exception instanceof Throwable) {
            $out['exception'] = self::describeThrowable($exception);
        }
        $route = $request->route();
        if (is_object($route) && method_exists($route, 'uri')) {
            $out['route'] = [
                'uri' => $route->uri(),
                'name' => $route->getName(),
                'action' => $route->getActionName(),
                'methods' => $route->methods(),
            ];
        }

        return $out;
    }

    /**
     * An exception as a recording holds it: its class, message (cut to 2000 bytes), file
     * (relative to the app when inside it) and line, and the exceptions it wraps (up to 5).
     *
     * @return array<string, mixed>
     */
    public static function describeThrowable(Throwable $e, ?string $base = null): array
    {
        $base ??= function_exists('base_path') ? rtrim(str_replace('\\', '/', (string) base_path()), '/').'/' : '';
        $one = static function (Throwable $t) use ($base): array {
            $file = str_replace('\\', '/', $t->getFile());

            return [
                'class' => $t::class,
                'message' => substr($t->getMessage(), 0, 2000),
                'file' => $base !== '' && str_starts_with($file, $base) ? substr($file, strlen($base)) : $file,
                'line' => $t->getLine(),
            ];
        };
        $out = $one($e);
        $previous = [];
        for ($p = $e->getPrevious(); $p !== null && count($previous) < 5; $p = $p->getPrevious()) {
            $previous[] = $one($p);
        }
        if ($previous !== []) {
            $out['previous'] = $previous;
        }

        return $out;
    }

    /**
     * Remembers the config the app booted with: its own leaves, plus the leaves only its deferred
     * providers set (deferredConfig), which load after the `booted` callbacks (the console
     * kernel's bootstrap() loads them all right after the providers boot; otherwise a service's
     * first resolution does, `laravel/tinker`'s provider among them) and which are not the test's
     * change. Also the storage and base paths config values are recorded against.
     *
     * @param array<string, mixed> $config
     * @param array<string, mixed> $deferred the deferred providers' leaves (deferredConfig)
     * @param list<string> $storage the storage path's spellings
     * @param list<string> $base the base path's spellings
     */
    public static function rememberBootConfig(array $config, array $deferred = [], array $storage = [], array $base = [], ?string $problem = null): void
    {
        [self::$bootConfig, self::$deferredKeys] = self::baseline($config, $deferred);
        self::$appPaths = ['storage' => $storage, 'base' => $base];
        self::$baselineProblem = $problem;
    }

    /**
     * The baseline configChanges compares with: the booted app's leaves, plus each leaf of the
     * deferred providers that the app doesn't have yet. Returns [leaves, the keys taken from
     * $deferred], the latter configChanges' `$optional`.
     *
     * @param array<array-key, mixed> $config
     * @param array<string, mixed> $deferred
     * @return array{0: array<string, mixed>, 1: array<string, true>}
     */
    public static function baseline(array $config, array $deferred): array
    {
        $leaves = self::configLeaves($config);
        $added = [];
        foreach ($deferred as $key => $value) {
            $key = (string) $key;
            // A leaf the app already has, or one under a leaf it has (a list the deferred
            // provider would merge into), keeps the app's own value.
            if (array_key_exists($key, $leaves) || self::underLeaf($key, $leaves)) {
                continue;
            }
            $leaves[$key] = $value;
            $added[$key] = true;
        }

        return [$leaves, $added];
    }

    /**
     * Whether a dot key lies under one of the leaves (`a.b.c` under the leaf `a.b`).
     *
     * @param array<string, mixed> $leaves
     */
    private static function underLeaf(string $key, array $leaves): bool
    {
        $parts = explode('.', $key);
        for ($i = count($parts) - 1; $i > 0; $i--) {
            if (array_key_exists(implode('.', array_slice($parts, 0, $i)), $leaves)) {
                return true;
            }
        }

        return false;
    }

    /**
     * The config leaves the app's deferred providers add: a fresh application of the app at
     * $basePath, booted in a separate PHP process as Laravel's tests boot it (the console kernel's
     * bootstrap, which loads the deferred providers once the others booted), then each deferred
     * service still not loaded; the leaves it gained after its providers booted (boot-config.php).
     * Never in the app under test: loading its deferred providers, or booting a second
     * application in its process (which re-points the container instance, the facades and
     * Eloquent's resolver), would change what is recorded. Once per process and base path.
     * Returns [leaves, problem].
     *
     * @return array{0: array<string, mixed>, 1: string|null}
     */
    public static function deferredConfig(string $basePath): array
    {
        if (isset(self::$deferredConfig[$basePath])) {
            return self::$deferredConfig[$basePath];
        }
        // The test process's environment, as Laravel reads it ($_SERVER, then $_ENV, then
        // getenv), without the recorder's own switch: the child records nothing.
        $env = [];
        foreach ([getenv(), $_ENV, $_SERVER] as $source) {
            foreach ((array) $source as $name => $value) {
                if (is_string($name) && preg_match('/^[A-Za-z_][A-Za-z0-9_]*$/', $name) === 1 && is_scalar($value)) {
                    $env[$name] = (string) $value;
                }
            }
        }
        foreach ([self::ENV, ReplayGuard::ENV, 'PHP_SELF', 'SCRIPT_NAME', 'SCRIPT_FILENAME', 'PATH_TRANSLATED', 'DOCUMENT_ROOT', 'REQUEST_TIME', 'REQUEST_TIME_FLOAT', 'argv', 'argc'] as $name) {
            unset($env[$name]);
        }
        $command = [PHP_BINARY, __DIR__.'/boot-config.php', $basePath];
        // stderr to a file: reading two pipes one after the other can deadlock on a full one.
        $errors = (string) tempnam(sys_get_temp_dir(), 'cognate-boot-config-');
        $process = @proc_open($command, [0 => ['pipe', 'r'], 1 => ['pipe', 'w'], 2 => ['file', $errors, 'w']], $pipes, $basePath, $env);
        if (! is_resource($process)) {
            @unlink($errors);

            return self::$deferredConfig[$basePath] = [[], 'could not start '.basename(__DIR__.'/boot-config.php')];
        }
        fclose($pipes[0]);
        $stdout = (string) stream_get_contents($pipes[1]);
        fclose($pipes[1]);
        $exit = proc_close($process);
        $stderr = (string) @file_get_contents($errors);
        @unlink($errors);
        $data = null;
        foreach (explode("\n", $stdout) as $line) {
            if (str_starts_with($line, 'COGNATE-BOOT-CONFIG ')) {
                $data = json_decode(substr($line, strlen('COGNATE-BOOT-CONFIG ')), true);
            }
        }
        if (! is_array($data) || ! is_array($data['deferred'] ?? null)) {
            $tail = trim(implode("\n", array_slice(explode("\n", trim($stderr."\n".$stdout)), -3)));

            return self::$deferredConfig[$basePath] = [[], 'the deferred providers\' config could not be read (exit '.$exit.'): '.mb_strimwidth($tail, 0, 500, '...')];
        }
        // A deferred provider that fails to load in the fresh app adds nothing: its keys, if a
        // test loads it, are reported as that test's changes.
        return self::$deferredConfig[$basePath] = [$data['deferred'], null];
    }

    /**
     * The leaves of a config array by dot key. An associative array is walked; anything else (a
     * scalar, null, a list, an empty array, an object) is a leaf, so a list the test changed is
     * carried whole.
     *
     * @param array<array-key, mixed> $config
     * @return array<string, mixed>
     */
    public static function configLeaves(array $config, string $prefix = ''): array
    {
        $out = [];
        foreach ($config as $key => $value) {
            $path = $prefix === '' ? (string) $key : $prefix.'.'.$key;
            if (is_array($value) && $value !== [] && ! array_is_list($value)) {
                foreach (self::configLeaves($value, $path) as $inner => $leaf) {
                    $out[(string) $inner] = $leaf;
                }
            } else {
                $out[$path] = $value;
            }
        }

        return $out;
    }

    /**
     * What the test changed in the config since the app booted, as the request line records it:
     *
     *  - `set`: dot key => the value the request saw. A leaf that is gone (the test replaced its
     *    parent array) carries its parent whole.
     *  - `secret`: keys whose value is a secret (ReplayGuard::isSecretConfigKey, or a secret key
     *    inside an array value). Their values are never recorded; such a request can't be
     *    replayed with the override.
     *  - `dropped`: `database.*` keys. The harness sets the database of every target itself and
     *    restores the snapshot the request ran on, so they are not carried.
     *  - `unreplayable`: keys whose value isn't plain data (an object, a closure).
     *  - `paths`: keys whose value holds an absolute path outside the app's storage and base
     *    path (ReplayGuard::isAbsolutePath), by name only: a path of the recording machine. A
     *    path inside them is in `set` with STORAGE_PATH_TOKEN or BASE_PATH_TOKEN in its place.
     *
     * Empty when nothing changed.
     *
     * @param array<string, mixed> $boot the boot config's leaves (configLeaves)
     * @param array<array-key, mixed> $config the config now
     * @param array<string, true> $optional leaves of $boot whose absence is no change (the
     *                                      deferred providers' keys a test never loaded)
     * @param list<string> $storage the app's storage path's spellings: a value under it is
     *                              recorded with ReplayGuard::STORAGE_PATH_TOKEN in its place
     * @param list<string> $base the base path's spellings, for ReplayGuard::BASE_PATH_TOKEN
     * @return array<string, mixed>
     */
    public static function configChanges(array $boot, array $config, array $optional = [], array $storage = [], array $base = []): array
    {
        $now = self::configLeaves($config);
        $changed = [];
        foreach ($now as $key => $value) {
            if (! array_key_exists($key, $boot) || $boot[$key] !== $value) {
                $changed[(string) $key] = true;
            }
        }
        foreach (array_keys($boot) as $key) {
            $key = (string) $key;
            if (array_key_exists($key, $now) || isset($optional[$key])) {
                continue;
            }
            $parts = explode('.', $key);
            $covered = false;
            for ($i = count($parts) - 1; $i > 0; $i--) {
                if (array_key_exists(implode('.', array_slice($parts, 0, $i)), $now)) {
                    $covered = true;
                    break;
                }
            }
            if (! $covered && count($parts) > 1) {
                $changed[implode('.', array_slice($parts, 0, -1))] = true;
            }
        }
        // A key under another changed key is carried by that one.
        $keys = array_keys($changed);
        sort($keys, SORT_STRING);
        $kept = [];
        foreach ($keys as $key) {
            $key = (string) $key;
            $under = false;
            foreach ($kept as $parent) {
                if (str_starts_with($key, $parent.'.')) {
                    $under = true;
                    break;
                }
            }
            if (! $under) {
                $kept[] = $key;
            }
        }

        $out = ['set' => [], 'secret' => [], 'dropped' => [], 'unreplayable' => [], 'paths' => []];
        foreach ($kept as $key) {
            $value = self::configValue($config, $key);
            if ($key === 'database' || str_starts_with($key, 'database.')) {
                $out['dropped'][] = $key;
            } elseif (($secret = ReplayGuard::secretConfigKeyIn($key, $value)) !== null) {
                $out['secret'][] = $secret;
            } elseif (! self::plainData($value)) {
                $out['unreplayable'][] = $key;
            } else {
                // The app's own paths travel as tokens each target resolves to its own storage
                // and base path; an absolute path elsewhere is the recording machine's, by name only.
                [$portable, $outside] = ReplayGuard::portableConfigValue($key, $value, $storage, $base);
                if ($outside !== null) {
                    $out['paths'][] = $outside;
                } else {
                    $out['set'][$key] = $portable;
                }
            }
        }

        return array_filter($out, static fn (array $list): bool => $list !== []);
    }

    /**
     * @param array<array-key, mixed> $config
     */
    private static function configValue(array $config, string $key): mixed
    {
        $value = $config;
        foreach (explode('.', $key) as $segment) {
            if (! is_array($value) || ! array_key_exists($segment, $value)) {
                return null;
            }
            $value = $value[$segment];
        }

        return $value;
    }

    private static function plainData(mixed $value): bool
    {
        if (is_array($value)) {
            foreach ($value as $item) {
                if (! self::plainData($item)) {
                    return false;
                }
            }

            return true;
        }
        if (is_float($value)) {
            return is_finite($value);
        }

        return $value === null || is_scalar($value);
    }

    private function writeContext(string $dir): void
    {
        if (self::$contextWritten) {
            return;
        }
        self::$contextWritten = true;
        $morphMap = class_exists(\Illuminate\Database\Eloquent\Relations\Relation::class) ? \Illuminate\Database\Eloquent\Relations\Relation::morphMap() : [];
        $context = [
            'schema' => self::SCHEMA,
            'laravel' => app()->version(),
            'php' => PHP_VERSION,
            'app_env' => app()->environment(),
            'app_url' => config('app.url'),
            'session_cookie' => config('session.cookie'),
            'default_guard' => config('auth.defaults.guard'),
            'guards' => array_keys((array) config('auth.guards', [])),
            'db_connection' => config('database.default'),
            'morph_map' => $morphMap === [] ? new \stdClass() : $morphMap,
        ];
        file_put_contents($dir.'/context.json', json_encode($context, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE)."\n");
    }

    /**
     * Appends the record with the next sequence number (a counter file under a lock, so
     * parallel test processes still get one order).
     *
     * @param array<string, mixed> $record
     */
    public static function append(string $dir, array $record): void
    {
        $handle = @fopen($dir.'/.seq', 'c+');
        $seq = 0;
        if ($handle !== false && flock($handle, LOCK_EX)) {
            $seq = (int) stream_get_contents($handle) + 1;
            ftruncate($handle, 0);
            rewind($handle);
            fwrite($handle, (string) $seq);
            fflush($handle);
            $record = ['seq' => $seq, ...$record];
            $line = json_encode($record, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_INVALID_UTF8_SUBSTITUTE | JSON_PRESERVE_ZERO_FRACTION);
            file_put_contents($dir.'/requests.jsonl', ($line !== false ? $line : json_encode(['seq' => $seq, 'type' => 'request', 'recorder_error' => 'unencodable record']))."\n", FILE_APPEND);
            flock($handle, LOCK_UN);
            fclose($handle);
        }
    }
}
