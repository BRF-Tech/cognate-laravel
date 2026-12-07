<?php

declare(strict_types=1);

namespace Cognate\Diff;

/**
 * Decides whether the replay shim (ActAs, the replay clock, CSRF off) may run.
 *
 * The shim lets a request choose which user it is authenticated as, so it must never be
 * active outside a replay copy made by `cognate-diff record` or `cognate-diff copy`. Every one
 * of these must hold, in this order:
 *
 * Process (checked once, at boot; when one fails the shim is not even registered and the
 * replay headers are ignored like any other unknown header):
 *  1. the environment variable COGNATE_DIFF_REPLAY is exactly "1";
 *  2. the app environment is not "production";
 *  3. the app's base path holds the marker `.cognate-diff-replay` (a regular file, not a
 *     symlink) with a 64-hex-digit token, the realpath of that same base path, and a
 *     workspace directory that holds `.cognate-diff-workdir` and contains the base path.
 *     Workspace never copies these markers from a source tree, so a checkout of the user's
 *     app never has a valid one.
 *
 * Request (checked for every request that carries a replay or bridge header, REPLAY_HEADERS and
 * BRIDGE_HEADERS; a failure answers
 * 403 with `X-Cognate-Replay-Diff-Error`, nothing reaches the app):
 *  4. the TCP peer (REMOTE_ADDR, never the proxy-aware client IP) is a loopback address;
 *  5. no forwarding header is present (a reverse proxy on the same host makes every peer
 *     loopback);
 *  6. `X-Cognate-Replay-Token` equals the marker's token (constant-time comparison).
 *
 * This class reads only its arguments and the marker files; it needs no Laravel.
 */
final class ReplayGuard
{
    public const ENV = 'COGNATE_DIFF_REPLAY';

    public const MARKER = '.cognate-diff-replay';

    public const WORKDIR_MARKER = '.cognate-diff-workdir';

    public const ACT_AS_HEADER = 'x-cognate-replay-act-as';

    public const TOKEN_HEADER = 'x-cognate-replay-token';

    public const NOW_HEADER = 'x-cognate-replay-now';

    /** `X-Cognate-Replay-Config`: config keys the recorded test changed before the request. */
    public const CONFIG_HEADER = 'x-cognate-replay-config';

    /**
     * Config keys whose values are secrets, with everything under them. They are never recorded
     * with their value and never accepted in `X-Cognate-Replay-Config`.
     */
    public const SECRET_CONFIG_KEYS = ['app.key', 'app.previous_keys'];

    /**
     * A config key is secret, too, when its last segment that isn't a list index is one of these
     * or ends with one (`password`, `db_password`, `api_key`, `private_key`, `webhook_secret`,
     * `access_token`, `sentry_dsn`, ...), in any letter case. The Rust replay shim
     * (`src/replay.rs` of a generated app) keeps the same list.
     */
    public const SECRET_CONFIG_NAMES = ['password', 'passwords', 'secret', 'secrets', 'key', 'keys', 'token', 'tokens', 'credentials', 'passphrase', 'dsn', 'salt'];

    /**
     * A recorded config value that is a path in the recording copy's storage directory starts
     * with this token instead of that directory; each target puts its own storage path back.
     */
    public const STORAGE_PATH_TOKEN = '{storage_path}';

    /** The same for a path elsewhere in the recording copy's base path (the app's directory). */
    public const BASE_PATH_TOKEN = '{base_path}';

    /** Base64 of the JSON list of answers the recording faked for the request's HTTP client calls. */
    public const HTTP_FAKES_HEADER = 'x-cognate-replay-http-fakes';

    /** The longest `X-Cognate-Replay-Http-Fakes` value accepted (bytes of base64). */
    public const MAX_HTTP_FAKES_BYTES = 262144;

    /** The most HTTP client answers one replayed request may carry. */
    public const MAX_HTTP_FAKES = 100;

    public const ERROR_HEADER = 'X-Cognate-Replay-Diff-Error';

    /**
     * The replay headers the harness sends and the bridge's own, lowercased: only a request that
     * carries one of them is a replay request. The connector's headers (X-Cognate-Route,
     * X-Cognate-Nonce, ...) aren't among them. The shared vectors (`headers`) pin both lists.
     */
    public const REPLAY_HEADERS = [
        'x-cognate-replay-config',
        'x-cognate-replay-now',
        'x-cognate-replay-http-fakes',
        'x-cognate-replay-act-as',
        'x-cognate-replay-acting-as',
        'x-cognate-replay-reconnect',
        'x-cognate-replay-token',
        'x-cognate-replay-diff-error',
        'x-cognate-replay-debug',
    ];

    public const BRIDGE_HEADERS = [
        'x-cognate-bridge-signature',
        'x-cognate-bridge-nonce',
        'x-cognate-bridge-timestamp',
        'x-cognate-bridge-forward',
        'x-cognate-bridge-download',
        'x-cognate-bridge-schema',
        'x-cognate-bridge-callback-id',
    ];

    /** Whether a header name is a replay or a bridge header. */
    public static function isReplayHeader(string $name): bool
    {
        $name = strtolower($name);

        return in_array($name, self::REPLAY_HEADERS, true) || in_array($name, self::BRIDGE_HEADERS, true);
    }

    /** Headers that mean a proxy forwarded the request: a loopback peer is then not the client. */
    public const FORWARDING_HEADERS = [
        'forwarded',
        'x-forwarded-for',
        'x-forwarded-host',
        'x-forwarded-proto',
        'x-forwarded-port',
        'x-forwarded-prefix',
        'x-forwarded-server',
        'x-real-ip',
        'x-client-ip',
        'x-cluster-client-ip',
        'true-client-ip',
        'cf-connecting-ip',
        'fastly-client-ip',
        'x-original-forwarded-for',
        'via',
    ];

    /**
     * Process-level check. Null when this process is a replay copy, otherwise the reason it is not.
     */
    public static function processProblem(string $basePath, mixed $envValue, ?string $appEnv): ?string
    {
        if ($envValue !== '1') {
            return self::ENV.' is not set to 1';
        }
        if ($appEnv === null || $appEnv === '' || strtolower($appEnv) === 'production') {
            return 'the app environment is production (or unknown)';
        }
        $marker = self::readMarker($basePath);

        return is_string($marker) ? $marker : null;
    }

    /**
     * The marker of a replay copy, or the reason the base path is not one.
     *
     * @return array{token: string, app: string, workspace: string}|string
     */
    public static function readMarker(string $basePath): array|string
    {
        $real = realpath($basePath);
        if ($real === false || ! is_dir($real)) {
            return 'the base path does not exist';
        }
        $real = self::normalize($real);
        $file = $real.'/'.self::MARKER;
        if (is_link($file) || ! is_file($file)) {
            return 'no '.self::MARKER.' marker: this is not a copy made by cognate-diff';
        }
        $data = json_decode((string) file_get_contents($file), true);
        if (! is_array($data) || ! is_string($data['token'] ?? null) || preg_match('/^[0-9a-f]{64}$/', $data['token']) !== 1) {
            return 'the '.self::MARKER.' marker has no valid token';
        }
        if (! is_string($data['app'] ?? null) || self::normalize($data['app']) !== $real) {
            return 'the '.self::MARKER.' marker was written for another directory';
        }
        $workspace = is_string($data['workspace'] ?? null) ? realpath($data['workspace']) : false;
        if ($workspace === false || ! is_file($workspace.'/'.self::WORKDIR_MARKER)) {
            return 'the marker\'s workspace is not a cognate-diff work directory';
        }
        $workspace = self::normalize($workspace);
        if (! str_starts_with($real.'/', $workspace.'/') || $real === $workspace) {
            return 'the app is not inside the marker\'s cognate-diff work directory';
        }

        return ['token' => $data['token'], 'app' => $real, 'workspace' => $workspace];
    }

    /**
     * Writes the marker into a copy cognate-diff made. Returns the token.
     */
    public static function writeMarker(string $appDir, string $workspace): string
    {
        $app = realpath($appDir);
        $work = realpath($workspace);
        if ($app === false || $work === false || ! is_file($work.'/'.self::WORKDIR_MARKER)) {
            throw new \RuntimeException('Cannot write a replay marker: '.$appDir.' is not inside a cognate-diff work directory.');
        }
        $token = bin2hex(random_bytes(32));
        $file = self::normalize($app).'/'.self::MARKER;
        if (is_link($file)) {
            throw new \RuntimeException('Refusing to write the replay marker through a symlink: '.$file);
        }
        $json = json_encode([
            'note' => 'Written by cognate-diff. This directory is a replay copy: with COGNATE_DIFF_REPLAY=1 it accepts X-Cognate-Replay-Act-As from loopback requests that carry this token. Never deploy it.',
            'token' => $token,
            'app' => self::normalize($app),
            'workspace' => self::normalize($work),
        ], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR);
        file_put_contents($file, $json."\n");
        @chmod($file, 0600);

        return $token;
    }

    /**
     * Request-level check, for a request that carries a replay or bridge header. Null when allowed.
     *
     * @param array<string, mixed> $server the request's server variables
     * @param array<string, mixed> $headers header names in lower case
     */
    public static function requestProblem(array $server, array $headers, string $token): ?string
    {
        $peer = is_string($server['REMOTE_ADDR'] ?? null) ? $server['REMOTE_ADDR'] : '';
        if (! self::isLoopback($peer)) {
            return 'the request did not come from a loopback address';
        }
        foreach (self::FORWARDING_HEADERS as $name) {
            if (array_key_exists($name, $headers)) {
                return 'the request carries a forwarding header ('.$name.')';
            }
        }
        $given = $headers[self::TOKEN_HEADER] ?? null;
        if (is_array($given)) {
            $given = count($given) === 1 ? reset($given) : null;
        }
        if (! is_string($given) || $given === '' || ! hash_equals($token, $given)) {
            return 'the replay token is missing or wrong';
        }

        return null;
    }

    public static function isLoopback(string $ip): bool
    {
        if (str_starts_with(strtolower($ip), '::ffff:')) {
            $ip = substr($ip, 7);
        }
        if (filter_var($ip, FILTER_VALIDATE_IP, FILTER_FLAG_IPV4) !== false) {
            return str_starts_with($ip, '127.');
        }
        if (filter_var($ip, FILTER_VALIDATE_IP, FILTER_FLAG_IPV6) !== false) {
            return inet_pton($ip) === inet_pton('::1');
        }

        return false;
    }

    /**
     * Whether a config key (`services.billing.secret`) holds a secret (see SECRET_CONFIG_KEYS and
     * SECRET_CONFIG_NAMES).
     */
    public static function isSecretConfigKey(string $key): bool
    {
        $key = strtolower($key);
        foreach (self::SECRET_CONFIG_KEYS as $secret) {
            if ($key === $secret || str_starts_with($key, $secret.'.')) {
                return true;
            }
        }
        $segments = explode('.', $key);
        $last = (string) array_pop($segments);
        while ($segments !== [] && ctype_digit($last)) {
            $last = (string) array_pop($segments);
        }
        foreach (self::SECRET_CONFIG_NAMES as $name) {
            if (str_ends_with($last, $name)) {
                return true;
            }
        }

        return false;
    }

    /**
     * The first secret key a config value sets: the key itself, or a key inside an array value
     * (`services.billing` => ['secret' => ...]). Null when none.
     */
    public static function secretConfigKeyIn(string $key, mixed $value): ?string
    {
        if (self::isSecretConfigKey($key)) {
            return $key;
        }
        if (is_array($value)) {
            foreach ($value as $inner => $item) {
                $found = self::secretConfigKeyIn($key.'.'.$inner, $item);
                if ($found !== null) {
                    return $found;
                }
            }
        }

        return null;
    }

    /**
     * Whether a string is an absolute file system path: a drive-letter path (`C:\x`, `C:/x`), or
     * a string that starts with `/` and whose first segment is a directory at the file system's
     * root (`/tmp/x`, `/home/x`). A URL path (`/`, `/api/v1`, `//cdn.test/x`) isn't one: its
     * first segment is empty or names no such directory.
     */
    public static function isAbsolutePath(string $value): bool
    {
        if (preg_match('#^[A-Za-z]:[\\\\/]#', $value) === 1) {
            return true;
        }
        if (! str_starts_with($value, '/')) {
            return false;
        }
        $first = explode('/', substr($value, 1), 2)[0];

        return $first !== '' && $first !== '.' && $first !== '..' && strpbrk($first, "\0\\") === false && @is_dir('/'.$first);
    }

    /**
     * A recorded config value with its paths made portable: a string under the recording copy's
     * storage path starts with STORAGE_PATH_TOKEN instead, one elsewhere under its base path with
     * BASE_PATH_TOKEN, recursively inside arrays. Returns [value, outside]: `outside` is the key
     * (dot path, under $key) of the first string that is an absolute path outside both, null when
     * there is none; such a value is never recorded.
     *
     * @param list<string> $storage the storage path's spellings (as given, and its realpath)
     * @param list<string> $base the base path's spellings
     * @return array{0: mixed, 1: string|null}
     */
    public static function portableConfigValue(string $key, mixed $value, array $storage, array $base): array
    {
        if (is_array($value)) {
            $out = [];
            foreach ($value as $inner => $item) {
                [$item, $outside] = self::portableConfigValue($key.'.'.$inner, $item, $storage, $base);
                if ($outside !== null) {
                    return [null, $outside];
                }
                $out[$inner] = $item;
            }

            return [$out, null];
        }
        if (! is_string($value)) {
            return [$value, null];
        }
        foreach ([[self::STORAGE_PATH_TOKEN, $storage], [self::BASE_PATH_TOKEN, $base]] as [$token, $roots]) {
            foreach ($roots as $root) {
                $root = rtrim($root, '/\\');
                if ($root !== '' && ($value === $root || str_starts_with($value, $root.'/') || str_starts_with($value, $root.'\\'))) {
                    return [$token.substr($value, strlen($root)), null];
                }
            }
        }

        return [$value, self::isAbsolutePath($value) ? $key : null];
    }

    /**
     * The first key (dot path, under $key) whose string value is an absolute path: a replayed
     * config value may only reach the app's own paths through the tokens. Null when none.
     */
    public static function absolutePathIn(string $key, mixed $value): ?string
    {
        if (is_array($value)) {
            foreach ($value as $inner => $item) {
                $found = self::absolutePathIn($key.'.'.$inner, $item);
                if ($found !== null) {
                    return $found;
                }
            }

            return null;
        }

        return is_string($value) && self::isAbsolutePath($value) ? $key : null;
    }

    /**
     * A replayed config value with the target's own paths in place of the tokens (see
     * portableConfigValue), recursively inside arrays.
     */
    public static function localConfigValue(mixed $value, string $storage, string $base): mixed
    {
        if (is_array($value)) {
            return array_map(static fn (mixed $item): mixed => self::localConfigValue($item, $storage, $base), $value);
        }
        if (! is_string($value)) {
            return $value;
        }
        foreach ([self::STORAGE_PATH_TOKEN => $storage, self::BASE_PATH_TOKEN => $base] as $token => $root) {
            if (str_starts_with($value, $token)) {
                return rtrim($root, '/\\').substr($value, strlen($token));
            }
        }

        return $value;
    }

    /**
     * Parses `X-Cognate-Replay-Config`: a JSON object of dot keys and the values the test gave them.
     * Returns [problem, overrides]; a problem (not JSON, not an object, a malformed key, a secret
     * key, an absolute path: the recording carries the app's own paths as tokens) refuses the
     * whole request.
     *
     * @return array{0: string|null, 1: array<string, mixed>}
     */
    public static function parseConfig(string $value): array
    {
        try {
            $data = json_decode($value, true, 64, JSON_THROW_ON_ERROR);
        } catch (\JsonException) {
            return ['X-Cognate-Replay-Config is not JSON', []];
        }
        if (! is_array($data) || ($data !== [] && array_is_list($data))) {
            return ['X-Cognate-Replay-Config must be a JSON object of config keys', []];
        }
        foreach ($data as $key => $item) {
            if (! is_string($key) || preg_match('/^[^.\s]+(\.[^.\s]+)*$/', $key) !== 1) {
                return ['X-Cognate-Replay-Config has a malformed config key: '.json_encode((string) $key), []];
            }
            $secret = self::secretConfigKeyIn($key, $item);
            if ($secret !== null) {
                return ['X-Cognate-Replay-Config may not set the secret config key '.$secret, []];
            }
            $path = self::absolutePathIn($key, $item);
            if ($path !== null) {
                return ['X-Cognate-Replay-Config may not set '.$path.' to an absolute path: only the app\'s own paths, as '.self::STORAGE_PATH_TOKEN.' or '.self::BASE_PATH_TOKEN, []];
            }
        }

        return [null, $data];
    }

    /**
     * Parses `<guard>:<id>`. Null when malformed.
     *
     * @return array{0: string, 1: string}|null
     */
    public static function parseActAs(string $value): ?array
    {
        if (preg_match('/^([A-Za-z0-9_.-]{1,64}):(.{1,191})$/s', $value, $m) !== 1) {
            return null;
        }

        return [$m[1], $m[2]];
    }

    /**
     * Parses an `X-Cognate-Replay-Http-Fakes` value: base64 of a JSON list of the answers the
     * recording faked for the request's HTTP client calls. Null when malformed.
     *
     * @return list<array<string, mixed>>|null
     */
    public static function decodeHttpFakes(string $value): ?array
    {
        if (strlen($value) > self::MAX_HTTP_FAKES_BYTES) {
            return null;
        }
        $json = base64_decode(trim($value), true);
        if (! is_string($json) || ! is_array(json_decode($json, false, 8))) {
            // Not JSON, or not a JSON list (an object decodes to stdClass here).
            return null;
        }
        $list = json_decode($json, true, 8);
        if (! is_array($list) || ! array_is_list($list) || count($list) > self::MAX_HTTP_FAKES) {
            return null;
        }
        foreach ($list as $fake) {
            if (! self::plainHttpFake($fake)) {
                return null;
            }
        }

        return $list;
    }

    /**
     * One recorded answer: only plain values PHP never instantiates anything from. A method
     * (an HTTP token), a URL, and either a status (100-599) with headers (name => list of text)
     * and a body (`text` or `base64`), or the message of a failed connection.
     */
    private static function plainHttpFake(mixed $fake): bool
    {
        if (! is_array($fake) || array_diff(array_keys($fake), ['method', 'url', 'status', 'headers', 'body', 'connection_failed']) !== []) {
            return false;
        }
        if (! is_string($fake['method'] ?? null) || preg_match('/^[A-Za-z]{1,16}$/', $fake['method']) !== 1 || ! is_string($fake['url'] ?? null)) {
            return false;
        }
        if (array_key_exists('connection_failed', $fake)) {
            return is_string($fake['connection_failed']) && ! isset($fake['status']) && ! isset($fake['headers']) && ! isset($fake['body']);
        }
        $status = $fake['status'] ?? 200;
        if (! is_int($status) || $status < 100 || $status > 599) {
            return false;
        }
        foreach ((array) ($fake['headers'] ?? []) as $name => $values) {
            if (! is_string($name) || ! is_array($values)) {
                return false;
            }
            foreach ($values as $v) {
                if (! is_string($v)) {
                    return false;
                }
            }
        }
        if (isset($fake['headers']) && ! is_array($fake['headers'])) {
            return false;
        }
        $body = $fake['body'] ?? null;
        if ($body !== null && (! is_array($body) || array_diff(array_keys($body), ['text', 'base64']) !== [] || count($body) !== 1 || ! is_string(reset($body)))) {
            return false;
        }

        return true;
    }

    /**
     * The answer for the next outgoing request of a replayed request: the next recorded one,
     * taken off the queue, when its method and URL are the request's. Null otherwise: the
     * request is a stray one.
     *
     * @param list<array<string, mixed>> $queue
     * @return array<string, mixed>|null
     */
    public static function nextHttpFake(array &$queue, string $method, string $url): ?array
    {
        $next = array_shift($queue);
        if (! is_array($next) || strtoupper((string) $next['method']) !== strtoupper($method) || (string) $next['url'] !== $url) {
            return null;
        }

        return $next;
    }

    private static function normalize(string $path): string
    {
        return rtrim(str_replace('\\', '/', $path), '/');
    }
}
