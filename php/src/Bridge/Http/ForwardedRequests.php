<?php

declare(strict_types=1);

namespace Phrust\Bridge\Http;

use Closure;
use Illuminate\Contracts\Config\Repository as Config;
use Illuminate\Http\Request;
use Phrust\Bridge\BridgeException;
use Phrust\Bridge\Callback\Reentry;
use Phrust\Bridge\Context\Contexts;
use Phrust\Bridge\Responder;
use Phrust\Bridge\Signer;
use Symfony\Component\HttpFoundation\Response;
use Throwable;

/**
 * `http_forward`: a browser request the Rust app forwards because a PHP package owns its route
 * (Filament, Livewire, Horizon's dashboard, ...). Prepended to the HTTP kernel's global
 * middleware, so it runs before everything else, including routing.
 *
 * The Rust app sends the request to `/{prefix}/forward{target}` with an envelope
 * (X-Phrust-Forward: the client's address, scheme, host, body length and contexts) and a
 * signature over the method, the target, the timestamp, the nonce and the envelope. This
 * middleware checks it like any bridge request (unsigned: 404; transport; signature; nonce),
 * checks the target against `phrust-bridge.forward.prefixes`, and rebuilds the request as the
 * browser sent it: path, query, client address, scheme and host come from the signed envelope
 * only. The rest of the global middleware and the route's middleware (sessions, auth, CSRF) then
 * run as for any request. The body is never read here: uploads stream through to PHP's own
 * parsing.
 *
 * The response gets X-Phrust-Signature over the request's nonce and the status; its body isn't
 * signed, because it is sent as it is produced.
 */
final class ForwardedRequests
{
    public const FORWARDED_ATTRIBUTE = 'phrust.bridge.forwarded';

    private const ENTERED_ATTRIBUTE = 'phrust.bridge.forward.contexts';

    /**
     * The longest `replay.http_fakes` / `replay.config` text an envelope may carry (bytes). They
     * exist only for differential replays (X-Phrust-Http-Fakes, X-Phrust-Config).
     */
    public const MAX_REPLAY_TEXT = 262144;

    public function __construct(
        private readonly Config $config,
        private readonly Guard $guard,
        private readonly Contexts $contexts,
    ) {
    }

    public function handle(Request $request, Closure $next): Response
    {
        $base = '/'.trim((string) $this->config->get('phrust-bridge.prefix', '_phrust'), '/').'/forward';
        $path = $request->getPathInfo();
        if ($path !== $base && ! str_starts_with($path, $base.'/')) {
            return $next($request);
        }

        $nonce = null;
        $key = null;
        try {
            $this->guard->requireSigned($request);
            $this->guard->checkTransport($request);
            $target = self::target($request, $base);
            $header = (string) $request->headers->get('X-Phrust-Forward', '');
            // The method the client sent and signed (crates/phrust/src/forward.rs signs the
            // request's own method), not the one a form's `_method` field or an
            // X-HTTP-Method-Override header asks for: getMethod() would apply that override and
            // refuse every forwarded form that uses it. The override still decides the route,
            // when the rebuilt request is routed.
            $method = $request->getRealMethod();
            [$nonce, $key] = $this->guard->verify(
                $request,
                static fn (string $timestamp, string $nonce): string => Signer::forwardPayload($method, $target, $timestamp, $nonce, $header),
            );
            $envelope = self::envelope($header);
            $this->checkTarget($target);
            $this->checkBody($request, $envelope);
            $this->contexts->enter($envelope['context']);
            $request->attributes->set(self::ENTERED_ATTRIBUTE, $envelope['context'] !== []);
        } catch (BridgeException $e) {
            return self::sign(Responder::error($request, $e), $nonce, $key);
        }

        // A forwarded request is the Rust app waiting too: synchronous callbacks are refused
        // while it runs (package events queue theirs, see EventCallbacks).
        Reentry::enter();
        try {
            $response = $next($this->rebuild($request, $target, $envelope));
        } finally {
            Reentry::leave();
        }

        return self::sign($response, $nonce, $key);
    }

    /**
     * Leaves the contexts after the response was sent, so a streamed body is produced inside
     * them too.
     */
    public function terminate(Request $request, Response $response): void
    {
        if ($request->attributes->get(self::ENTERED_ATTRIBUTE) === true) {
            try {
                $this->contexts->leaveAll();
            } catch (Throwable) {
            }
        }
    }

    /**
     * Whether this process is a differential-test replay copy: `Phrust\Diff\DiffServiceProvider`
     * binds the replay shim only then (PHRUST_DIFF_REPLAY=1, not production, a valid marker).
     */
    private static function replayShimActive(): bool
    {
        return class_exists(\Phrust\Diff\ActAs::class)
            && \Illuminate\Container\Container::getInstance()->bound(\Phrust\Diff\ActAs::class);
    }

    private static function warn(string $message): void
    {
        try {
            \Illuminate\Container\Container::getInstance()->make('log')->warning($message);
        } catch (Throwable) {
        }
    }

    private static function sign(Response $response, ?string $nonce, ?string $key): Response
    {
        if ($nonce !== null && $key !== null) {
            $response->headers->set('X-Phrust-Signature', Signer::sign($key, Signer::forwardResponsePayload($nonce, $response->getStatusCode())));
        }

        return $response;
    }

    /**
     * The original target, as the browser sent it: the raw request URI after `{base}`.
     */
    private static function target(Request $request, string $base): string
    {
        $uri = (string) $request->server->get('REQUEST_URI', '');
        if (! str_starts_with($uri, $base.'/')) {
            throw new BridgeException(400, 'bad_request', 'The forwarded target must start with `/`.');
        }

        return substr($uri, strlen($base));
    }

    /**
     * @return array{for: string, proto: string, host: string, length: int|null, context: array<string, string>, replay: array{token: string, act_as: string|null, now: string|null, http_fakes: string|null, config: string|null}|null}
     */
    private static function envelope(string $header): array
    {
        $json = base64_decode(strtr($header, '-_', '+/'), true);
        try {
            $envelope = is_string($json) ? json_decode($json, true, 4, JSON_THROW_ON_ERROR) : null;
        } catch (\JsonException) {
            $envelope = null;
        }
        if (! is_array($envelope)) {
            throw BridgeException::badRequest('X-Phrust-Forward is not a valid envelope.');
        }

        $for = $envelope['for'] ?? null;
        $proto = $envelope['proto'] ?? null;
        $host = $envelope['host'] ?? null;
        $length = $envelope['length'] ?? null;
        $context = $envelope['context'] ?? [];
        if (! is_string($for) || filter_var($for, FILTER_VALIDATE_IP) === false) {
            throw BridgeException::badRequest('The envelope\'s `for` must be an IP address.');
        }
        if ($proto !== 'http' && $proto !== 'https') {
            throw BridgeException::badRequest('The envelope\'s `proto` must be http or https.');
        }
        if (! is_string($host) || ! preg_match('/^(?:[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?(?:\.[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?)*|\[[0-9A-Fa-f:.]+\])(?::\d{1,5})?$/', $host)) {
            throw BridgeException::badRequest('The envelope\'s `host` must be a host name, with an optional port.');
        }
        if ($length !== null && (! is_int($length) || $length < 0)) {
            throw BridgeException::badRequest('The envelope\'s `length` must be a byte count or null.');
        }
        if (! is_array($context)) {
            throw BridgeException::badRequest('The envelope\'s `context` must be an object.');
        }
        $replay = $envelope['replay'] ?? null;
        if ($replay !== null) {
            $text = static fn (mixed $value): bool => $value === null || (is_string($value) && strlen($value) <= self::MAX_REPLAY_TEXT);
            $valid = is_array($replay)
                && is_string($replay['token'] ?? null)
                && (($replay['act_as'] ?? null) === null || is_string($replay['act_as']))
                && (($replay['now'] ?? null) === null || is_string($replay['now']))
                && $text($replay['http_fakes'] ?? null)
                && $text($replay['config'] ?? null);
            if (! $valid) {
                throw BridgeException::badRequest('The envelope\'s `replay` must hold a token, and optionally act_as, now, and http_fakes and config as text of at most '.self::MAX_REPLAY_TEXT.' bytes.');
            }
            $replay = [
                'token' => $replay['token'],
                'act_as' => $replay['act_as'] ?? null,
                'now' => $replay['now'] ?? null,
                'http_fakes' => $replay['http_fakes'] ?? null,
                'config' => $replay['config'] ?? null,
            ];
        }

        return ['for' => $for, 'proto' => $proto, 'host' => $host, 'length' => $length, 'context' => Contexts::validate($context), 'replay' => $replay];
    }

    /**
     * Only paths under `phrust-bridge.forward.prefixes`, compared after percent-decoding (as the
     * router matches them), without `.` or `..` segments, and never the bridge's own endpoints.
     */
    private function checkTarget(string $target): void
    {
        $path = rawurldecode((string) strtok($target, '?'));
        $segments = explode('/', $path);
        foreach ($segments as $segment) {
            if ($segment === '.' || $segment === '..') {
                throw new BridgeException(400, 'bad_request', 'The forwarded path has a `.` or `..` segment.');
            }
        }
        $bridge = '/'.trim((string) $this->config->get('phrust-bridge.prefix', '_phrust'), '/');
        if (self::under($path, $bridge)) {
            throw new BridgeException(404, 'not_forwarded', 'The bridge\'s own endpoints are never forwarded.');
        }

        foreach ((array) $this->config->get('phrust-bridge.forward.prefixes', []) as $prefix) {
            if ($prefix === '{livewire}') {
                $prefix = self::livewirePrefix((string) $this->config->get('app.key', ''));
            }
            if (is_string($prefix) && $prefix !== '' && self::under($path, '/'.trim($prefix, '/'))) {
                return;
            }
        }

        throw new BridgeException(404, 'not_forwarded', 'The path is not under phrust-bridge.forward.prefixes.');
    }

    /**
     * `{livewire}` in the prefixes: Livewire's endpoint prefix, which it computes from the app
     * key (`EndpointResolver::prefix()`), so the generated app can't write it down.
     */
    public static function livewirePrefix(string $appKey): string
    {
        $resolver = 'Livewire\\Mechanisms\\HandleRequests\\EndpointResolver';
        if (class_exists($resolver) && method_exists($resolver, 'prefix')) {
            return (string) $resolver::prefix();
        }

        return '/livewire-'.substr(hash('sha256', $appKey.'livewire-endpoint'), 0, 8);
    }

    private static function under(string $path, string $prefix): bool
    {
        // A prefix ending in `$` is one exact path: `/$` is the home page alone.
        if (str_ends_with($prefix, '$')) {
            return $path === substr($prefix, 0, -1);
        }

        return $prefix === '/' || $path === $prefix || str_starts_with($path, $prefix.'/');
    }

    /**
     * @param  array{length: int|null}  $envelope
     */
    private function checkBody(Request $request, array $envelope): void
    {
        $declared = $request->headers->get('Content-Length');
        $declared = $declared === null || $declared === '' ? null : (int) $declared;
        $max = (int) $this->config->get('phrust-bridge.forward.max_body', 64 * 1024 * 1024);
        if (($declared ?? 0) > $max) {
            throw new BridgeException(413, 'body_too_large', 'The request body is too large.');
        }
        if ($request->headers->has('Transfer-Encoding') || ($declared ?? 0) !== ($envelope['length'] ?? 0)) {
            throw BridgeException::badRequest('The request body does not match the envelope\'s length.');
        }
    }

    /**
     * The request as the browser sent it to the Rust app.
     *
     * @param  array{for: string, proto: string, host: string}  $envelope
     */
    private function rebuild(Request $request, string $target, array $envelope): Request
    {
        $server = $request->server->all();
        foreach (array_keys($server) as $name) {
            if (str_starts_with((string) $name, 'HTTP_X_PHRUST_')) {
                unset($server[$name]);
            }
        }
        unset($server['PATH_INFO'], $server['ORIG_PATH_INFO'], $server['UNENCODED_URL'], $server['IIS_WasUrlRewritten'], $server['REDIRECT_URL']);

        $secure = $envelope['proto'] === 'https';
        $query = str_contains($target, '?') ? substr($target, strpos($target, '?') + 1) : '';
        if (preg_match('/^(.*):(\d{1,5})$/', $envelope['host'], $match) && ! str_ends_with($envelope['host'], ']')) {
            [$name, $port] = [$match[1], (int) $match[2]];
        } else {
            [$name, $port] = [$envelope['host'], $secure ? 443 : 80];
        }
        $server['REQUEST_URI'] = $target;
        $server['QUERY_STRING'] = $query;
        $server['REMOTE_ADDR'] = $envelope['for'];
        $server['HTTP_HOST'] = $envelope['host'];
        $server['SERVER_NAME'] = trim($name, '[]');
        $server['SERVER_PORT'] = $port;
        $server['REQUEST_SCHEME'] = $envelope['proto'];
        if ($secure) {
            $server['HTTPS'] = 'on';
        } else {
            unset($server['HTTPS']);
        }
        if (isset($server['PHP_SELF']) && str_contains((string) $server['PHP_SELF'], '/forward/')) {
            $server['PHP_SELF'] = $server['SCRIPT_NAME'] ?? '/index.php';
        }
        // A differential-test replay the Rust app checked and signed into the envelope: the
        // replay headers go back on the request for the replay shim (Phrust\Diff\ActAs), which
        // only a replay copy registers and which checks them again. Anywhere else they are
        // unknown headers.
        if (is_array($envelope['replay'] ?? null)) {
            $server['HTTP_X_PHRUST_REPLAY_TOKEN'] = $envelope['replay']['token'];
            if (is_string($envelope['replay']['act_as'])) {
                $server['HTTP_X_PHRUST_ACT_AS'] = $envelope['replay']['act_as'];
            }
            if (is_string($envelope['replay']['now'])) {
                $server['HTTP_X_PHRUST_NOW'] = $envelope['replay']['now'];
            }
            // The recorded answers of the request's HTTP client calls and its test's config:
            // only a replay copy's shim reads them (ActAs, which parses and bounds them as it
            // does the direct headers). Anywhere else they are dropped and logged, so a
            // production app never installs fakes or changes its config from an envelope.
            foreach (['http_fakes' => 'HTTP_X_PHRUST_HTTP_FAKES', 'config' => 'HTTP_X_PHRUST_CONFIG'] as $field => $variable) {
                if (! is_string($envelope['replay'][$field] ?? null)) {
                    continue;
                }
                if (self::replayShimActive()) {
                    $server[$variable] = $envelope['replay'][$field];
                } else {
                    self::warn('phrust-bridge: a forwarded request carried replay.'.$field.' outside a replay copy; ignored');
                }
            }
        }

        parse_str($query, $parameters);
        $forwarded = $request->duplicate($parameters, null, null, null, null, $server);
        $forwarded->attributes->set(self::FORWARDED_ATTRIBUTE, true);

        return $forwarded;
    }
}
