<?php

declare(strict_types=1);

namespace Cognate\Bridge\Http;

use Closure;
use Illuminate\Contracts\Config\Repository as Config;
use Illuminate\Http\Request;
use Illuminate\Routing\Events\RouteMatched;
use Cognate\Bridge\BridgeException;
use Cognate\Bridge\Callback\Reentry;
use Cognate\Bridge\Connector\ConnectorRefusal;
use Cognate\Bridge\Connector\RoutingTable;
use Cognate\Bridge\Context\Contexts;
use Cognate\Bridge\Responder;
use Cognate\Bridge\Signer;
use Symfony\Component\HttpFoundation\Response;
use Symfony\Component\HttpKernel\Exception\HttpException;
use Throwable;

/**
 * `http_forward`: a browser request the Rust app forwards because a PHP package owns its route
 * (Filament, Livewire, Horizon's dashboard, ...). Prepended to the HTTP kernel's global
 * middleware, so it runs before everything else, including routing.
 *
 * The Rust app sends the request to `/{prefix}/forward{target}` with an envelope
 * (X-Cognate-Bridge-Forward: the client's address, scheme, host, body length and contexts) and a
 * signature over the method, the target, the timestamp, the nonce and the envelope. This
 * middleware checks it like any bridge request (unsigned: 404; transport; signature; nonce),
 * checks the target against `cognate-bridge.forward.prefixes`, and rebuilds the request as the
 * browser sent it: path, query, client address, scheme and host come from the signed envelope
 * only. The rest of the global middleware and the route's middleware (sessions, auth, CSRF) then
 * run as for any request. Validate the signed request before entering contexts. For parsed
 * uploads, use PHP's file metadata without buffering the files.
 *
 * The response gets X-Cognate-Bridge-Signature over the request's nonce and the status; its body isn't
 * signed, because it is sent as it is produced.
 *
 * A forward from the connector (docs/connector.md) names the signed routing table it was matched
 * with (`table`: version and digest), and either the PHP route it matched (`route`) or why PHP
 * gets it without one (`fallback`: unmatched, approx, prefix, reroute:flash_pending, reroute:input). Such a
 * forward is accepted by the table, not by the prefix list: the table must be one of
 * `cognate-bridge.connector.table` / `previous_table`, the route must be PHP's in it, and PHP's own
 * router must match the rebuilt request to that same route before any of its middleware or its
 * handler runs. Otherwise the answer is a signed `409` whose X-Cognate-Directive says why
 * (`table_unknown`, `route_not_php`, `route_mismatch`); the connector answers the client `502`.
 *
 * A generated app forwards the routes it couldn't translate the same way without a table: the
 * envelope names the `route`, which `cognate-bridge.forward.routes` must list, and PHP's router
 * must match it. The other methods of the same path and the paths below it stay closed. When the
 * app can't tell the route, the envelope has a `fallback` (`approx`, `unmatched`) instead, and the
 * route PHP's router matches must be a listed one.
 */
final class ForwardedRequests
{
    public const FORWARDED_ATTRIBUTE = 'cognate.bridge.forwarded';

    private const ENTERED_ATTRIBUTE = 'cognate.bridge.forward.contexts';

    /** The routes PHP's router may match (RouteMatched): the one the sender matched, or the listed ones. */
    public const EXPECTED_ROUTE_ATTRIBUTE = 'cognate.bridge.connector.expected';

    /** The route PHP's router matched for a forward that names one. */
    public const MATCHED_ROUTE_ATTRIBUTE = 'cognate.bridge.connector.matched';

    /** The fallbacks a forward from the connector may name. */
    public const FALLBACKS = ['unmatched', 'approx', 'prefix', 'reroute:flash_pending', 'reroute:input'];

    /**
     * The longest `replay.http_fakes` / `replay.config` text an envelope may carry (bytes). They
     * exist only for differential replays (X-Cognate-Replay-Http-Fakes, X-Cognate-Replay-Config).
     */
    public const MAX_REPLAY_TEXT = 262144;

    public function __construct(
        private readonly Config $config,
        private readonly Guard $guard,
        private readonly Contexts $contexts,
        private readonly ForwardGuard $forwardGuard,
    ) {
    }

    public function handle(Request $request, Closure $next): Response
    {
        $base = '/'.trim((string) $this->config->get('cognate-bridge.prefix', '_cognate-bridge'), '/').'/forward';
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
            $header = (string) $request->headers->get('X-Cognate-Bridge-Forward', '');
            // The method the client sent and signed (crates/cognate/src/forward.rs signs the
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
            $expected = $this->routing($envelope);
            try {
                $prefix = $this->checkTarget($target, $envelope['table'] === null && $expected === null);
                $this->checkBody($request, $envelope);
                $failure = $this->forwardGuard->check(
                    $request, $target, $envelope['host'], $envelope['length'] ?? 0, $envelope['route'], $envelope['proto'],
                );
            } catch (BridgeException $e) {
                if (! in_array($e->status, [400, 413, 415], true)) {
                    throw $e;
                }
                $failure = [$e->status, $e->errorCode];
            }
            if ($failure !== null) {
                [$status, $rule] = $failure;
                self::warn('PHP forward refused route='.($envelope['route'] ?? $method.' '.($prefix ?? $envelope['fallback'] ?? 'forward')).' rule='.$rule);

                return self::sign(new Response('', $status, ['Cache-Control' => 'no-store']), $nonce, $key);
            }
            $this->contexts->enter($envelope['context']);
            $request->attributes->set(self::ENTERED_ATTRIBUTE, $envelope['context'] !== []);
        } catch (ConnectorRefusal $e) {
            return self::sign(self::refusal($request, $e, (string) $nonce, (string) $key), $nonce, $key);
        } catch (BridgeException $e) {
            return self::sign(Responder::error($request, $e), $nonce, $key);
        }

        $forwarded = $this->rebuild($request, $target, $envelope);
        if ($expected !== null) {
            $appKey = (string) $this->config->get('app.key', '');
            $expected = array_map(static fn (mixed $id): string => self::keyed((string) $id, $appKey), $expected);
            $forwarded->attributes->set(self::EXPECTED_ROUTE_ATTRIBUTE, $expected);
        }
        // A forwarded request is the Rust app waiting too: synchronous callbacks are refused
        // while it runs (package events queue theirs, see EventCallbacks).
        Reentry::enter();
        try {
            $response = $next($forwarded);
        } finally {
            Reentry::leave();
        }

        if ($expected !== null) {
            $matched = $forwarded->attributes->get(self::MATCHED_ROUTE_ATTRIBUTE);
            // Without a table, an answer PHP gave before its router matched a route is its own:
            // maintenance mode, a global middleware's, or a 404 of its router.
            if (! self::isOne($matched, $expected) && ($matched !== null || $envelope['table'] !== null)) {
                $refusal = new ConnectorRefusal('route_mismatch', 'PHP\'s router matches another route than the connector named.', $envelope['route'], is_string($matched) ? $matched : null);

                return self::sign(self::refusal($request, $refusal, (string) $nonce, (string) $key), $nonce, $key);
            }
        }

        return self::sign($response, $nonce, $key);
    }

    /**
     * The routes PHP's router may match: the one the sender names, or every route of
     * `cognate-bridge.forward.routes` for a fallback without a table. Null for a forward by
     * prefix, or with a table and a fallback. A forward with a table is accepted by the table; one
     * without, by the list.
     *
     * @param  array{route: string|null, table: array{version: int, digest: string}|null, fallback: string|null}  $envelope
     * @return list<mixed>|null
     */
    private function routing(array $envelope): ?array
    {
        $named = $envelope['table'];
        if ($named === null) {
            $listed = array_values((array) $this->config->get('cognate-bridge.forward.routes', []));
            if ($envelope['fallback'] !== null) {
                if ($envelope['route'] !== null || $listed === [] || ! in_array($envelope['fallback'], ['approx', 'unmatched'], true)) {
                    throw BridgeException::badRequest('A forward with a fallback names its routing table, or leaves the route to cognate-bridge.forward.routes (approx, unmatched).');
                }

                return $listed;
            }
            if ($envelope['route'] === null) {
                return null;
            }
            if (! in_array($envelope['route'], $listed, true)) {
                throw new ConnectorRefusal('route_not_php', 'cognate-bridge.forward.routes doesn\'t list the route the forward names.', $envelope['route']);
            }

            return [$envelope['route']];
        }
        if (($envelope['route'] === null) === ($envelope['fallback'] === null)) {
            throw BridgeException::badRequest('A routed forward names a route or a fallback, not both.');
        }
        $table = null;
        foreach ($this->tables() as $loaded) {
            if ($loaded->version === $named['version'] && hash_equals($loaded->digest, $named['digest'])) {
                $table = $loaded;
            }
        }
        if ($table === null) {
            throw new ConnectorRefusal('table_unknown', 'The routing table the forward names isn\'t one this app has loaded.');
        }
        if ($envelope['fallback'] !== null) {
            return null;
        }
        if ($table->owner($envelope['route']) !== 'php') {
            throw new ConnectorRefusal('route_not_php', 'The routing table doesn\'t give this route to PHP.', $envelope['route']);
        }

        return [$envelope['route']];
    }

    /**
     * The routing tables this app accepts: `cognate-bridge.connector.table`, and the previous one
     * while a deploy rolls. A configured table that can't be read is logged and accepts nothing.
     *
     * @return list<RoutingTable>
     */
    private function tables(): array
    {
        $appKey = (string) $this->config->get('app.key', '');
        if ($appKey === '') {
            return [];
        }
        $keys = Signer::keys($appKey, array_values((array) $this->config->get('app.previous_keys', [])), Signer::TABLE_CONTEXT);
        $tables = [];
        foreach (['table', 'previous_table'] as $setting) {
            $path = $this->config->get('cognate-bridge.connector.'.$setting);
            if (! is_string($path) || $path === '') {
                continue;
            }
            try {
                $tables[] = RoutingTable::load($path, $keys);
            } catch (BridgeException $e) {
                self::warn('cognate-bridge: cognate-bridge.connector.'.$setting.': '.$e->getMessage());
            }
        }

        return $tables;
    }

    /**
     * A refused routed forward: a signed `409` whose X-Cognate-Directive (an `error` directive,
     * signed with the key that verified the forward and bound to its nonce) tells the connector
     * why.
     */
    private static function refusal(Request $request, ConnectorRefusal $refusal, string $nonce, string $key): Response
    {
        $response = Responder::error($request, new BridgeException(409, $refusal->error, $refusal->getMessage()));
        $directive = ['code' => $refusal->error, 'kind' => 'error', 'v' => 1];
        if ($refusal->expected !== null) {
            $directive['expected'] = $refusal->expected;
        }
        if ($refusal->matched !== null) {
            $directive['matched'] = $refusal->matched;
        }
        ksort($directive, SORT_STRING);
        $header = rtrim(strtr(base64_encode((string) json_encode($directive, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR)), '+/', '-_'), '=');
        $response->headers->set('X-Cognate-Directive', $header);
        $response->headers->set('X-Cognate-Directive-Signature', Signer::sign($key, Signer::directivePayload($nonce, 409, $header)));

        return $response;
    }

    /**
     * RouteMatched, for a forward that may only match certain routes: records the route PHP's
     * router matched, and stops any other before its middleware and handler run.
     */
    public static function routeMatched(RouteMatched $event): void
    {
        $expected = $event->request->attributes->get(self::EXPECTED_ROUTE_ATTRIBUTE);
        if (! is_array($expected)) {
            return;
        }
        $matched = RoutingTable::routeId($event->route);
        if (! self::isOne($matched, $expected) && self::answersOptions($event, $matched)) {
            return;
        }
        $event->request->attributes->set(self::MATCHED_ROUTE_ATTRIBUTE, $matched);
        if (! self::isOne($matched, $expected)) {
            throw new HttpException(409, 'The route PHP matched isn\'t the one the connector named.');
        }
    }

    /**
     * A route's ID or regex as this app has it. `@livewire_key@` stands for the part of
     * Livewire's paths that it computes from the app key.
     */
    public static function keyed(string $text, string $appKey): string
    {
        return str_contains($text, '@livewire_key@')
            ? str_replace('@livewire_key@', substr(self::livewirePrefix($appKey), strlen('/livewire-')), $text)
            : $text;
    }

    /**
     * Whether a route is one of these IDs. `@app_key@` stands for a part of the path that is
     * another in every app: the router matched the route, so it may be anything there.
     *
     * @param  list<string>  $ids
     */
    private static function isOne(mixed $matched, array $ids): bool
    {
        if (! is_string($matched) || in_array($matched, $ids, true)) {
            return is_string($matched);
        }
        foreach ($ids as $id) {
            if (str_contains($id, '@app_key@')
                && preg_match('#^'.str_replace('@app_key@', '[^/ ]+', preg_quote($id, '#')).'$#uD', $matched) === 1) {
                return true;
            }
        }

        return false;
    }

    /**
     * Whether this is the router's own answer to OPTIONS (AbstractRouteCollection::
     * getRouteForMethods): a route it makes up for the request, which the app never registered.
     */
    private static function answersOptions(RouteMatched $event, string $matched): bool
    {
        if (! $event->request->isMethod('OPTIONS')) {
            return false;
        }
        foreach (\Illuminate\Container\Container::getInstance()->make('router')->getRoutes()->getRoutes() as $route) {
            if (RoutingTable::routeId($route) === $matched) {
                return false;
            }
        }

        return true;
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
     * Whether this process is a differential-test replay copy: `Cognate\Diff\DiffServiceProvider`
     * binds the replay shim only then (COGNATE_DIFF_REPLAY=1, not production, a valid marker).
     */
    private static function replayShimActive(): bool
    {
        return class_exists(\Cognate\Diff\ActAs::class)
            && \Illuminate\Container\Container::getInstance()->bound(\Cognate\Diff\ActAs::class);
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
        $response->headers->remove('X-Powered-By');
        $response->headers->remove('X-PHP-Version');
        if (stripos(implode(' ', $response->headers->all('server')), 'php') !== false) {
            $response->headers->remove('Server');
        }
        if ($nonce !== null && $key !== null) {
            $response->headers->set('X-Cognate-Bridge-Signature', Signer::sign($key, Signer::forwardResponsePayload($nonce, $response->getStatusCode())));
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
     * @return array{for: string, proto: string, host: string, length: int|null, context: array<string, string>, replay: array{token: string, act_as: string|null, now: string|null, http_fakes: string|null, config: string|null}|null, route: string|null, table: array{version: int, digest: string}|null, fallback: string|null, replayable: bool|null}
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
            throw BridgeException::badRequest('X-Cognate-Bridge-Forward is not a valid envelope.');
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
            if ($valid && array_key_exists('reconnect', $replay) && ! is_bool($replay['reconnect'])) {
                $valid = false;
            }
            if (! $valid) {
                throw BridgeException::badRequest('The envelope\'s `replay` must hold a token, and optionally act_as, now, reconnect, and http_fakes and config as text of at most '.self::MAX_REPLAY_TEXT.' bytes.');
            }
            $replay = [
                'token' => $replay['token'],
                'act_as' => $replay['act_as'] ?? null,
                'now' => $replay['now'] ?? null,
                'http_fakes' => $replay['http_fakes'] ?? null,
                'config' => $replay['config'] ?? null,
            ];
        }

        // The connector's routing (docs/connector.md), or the route alone: a generated app's.
        $route = $envelope['route'] ?? null;
        if ($route !== null && (! is_string($route) || $route === '' || strlen($route) > 4096)) {
            throw BridgeException::badRequest('The envelope\'s `route` must be a route ID.');
        }
        $table = $envelope['table'] ?? null;
        if ($table !== null) {
            $valid = is_array($table)
                && is_int($table['version'] ?? null)
                && is_string($table['digest'] ?? null)
                && preg_match('/^sha256:[0-9a-f]{64}$/', $table['digest']) === 1;
            if (! $valid) {
                throw BridgeException::badRequest('The envelope\'s `table` must hold a version and a sha256 digest.');
            }
            $table = ['version' => $table['version'], 'digest' => $table['digest']];
        }
        $fallback = $envelope['fallback'] ?? null;
        if ($fallback !== null && ! in_array($fallback, self::FALLBACKS, true)) {
            throw BridgeException::badRequest('The envelope\'s `fallback` must be one of '.implode(', ', self::FALLBACKS).'.');
        }
        $replayable = $envelope['replayable'] ?? null;
        if ($replayable !== null && ! is_bool($replayable)) {
            throw BridgeException::badRequest('The envelope\'s `replayable` must be true or false.');
        }

        return ['for' => $for, 'proto' => $proto, 'host' => $host, 'length' => $length, 'context' => Contexts::validate($context), 'replay' => $replay, 'route' => $route, 'table' => $table, 'fallback' => $fallback, 'replayable' => $replayable];
    }

    /**
     * Only paths under `cognate-bridge.forward.prefixes` (for a forward without a routing table),
     * compared after percent-decoding (as the router matches them), without `.` or `..`
     * segments, and never the bridge's own endpoints.
     */
    private function checkTarget(string $target, bool $byPrefix = true): ?string
    {
        $path = rawurldecode((string) strtok($target, '?'));
        $segments = explode('/', $path);
        foreach ($segments as $segment) {
            if ($segment === '.' || $segment === '..') {
                throw new BridgeException(400, 'bad_request', 'The forwarded path has a `.` or `..` segment.');
            }
        }
        $bridge = '/'.trim((string) $this->config->get('cognate-bridge.prefix', '_cognate-bridge'), '/');
        if (self::under($path, $bridge)) {
            throw new BridgeException(404, 'not_forwarded', 'The bridge\'s own endpoints are never forwarded.');
        }
        if (! $byPrefix) {
            return null;
        }

        foreach ((array) $this->config->get('cognate-bridge.forward.prefixes', []) as $prefix) {
            if ($prefix === '{livewire}') {
                $prefix = self::livewirePrefix((string) $this->config->get('app.key', ''));
            }
            if (is_string($prefix) && $prefix !== '' && self::under($path, '/'.trim($prefix, '/'))) {
                return $prefix;
            }
        }

        throw new BridgeException(404, 'not_forwarded', 'The path is not under cognate-bridge.forward.prefixes.');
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
        $max = (int) $this->config->get('cognate-bridge.forward.max_body', 64 * 1024 * 1024);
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
            if (str_starts_with((string) $name, 'HTTP_X_COGNATE_')) {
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
        // replay headers go back on the request for the replay shim (Cognate\Diff\ActAs), which
        // only a replay copy registers and which checks them again. Anywhere else they are
        // unknown headers.
        if (is_array($envelope['replay'] ?? null)) {
            $server['HTTP_X_COGNATE_REPLAY_TOKEN'] = $envelope['replay']['token'];
            if (is_string($envelope['replay']['act_as'])) {
                $server['HTTP_X_COGNATE_REPLAY_ACT_AS'] = $envelope['replay']['act_as'];
            }
            if (is_string($envelope['replay']['now'])) {
                $server['HTTP_X_COGNATE_REPLAY_NOW'] = $envelope['replay']['now'];
            }
            // The recorded answers of the request's HTTP client calls and its test's config:
            // only a replay copy's shim reads them (ActAs, which parses and bounds them as it
            // does the direct headers). Anywhere else they are dropped and logged, so a
            // production app never installs fakes or changes its config from an envelope.
            foreach (['http_fakes' => 'HTTP_X_COGNATE_REPLAY_HTTP_FAKES', 'config' => 'HTTP_X_COGNATE_REPLAY_CONFIG'] as $field => $variable) {
                if (! is_string($envelope['replay'][$field] ?? null)) {
                    continue;
                }
                if (self::replayShimActive()) {
                    $server[$variable] = $envelope['replay'][$field];
                } else {
                    self::warn('cognate-bridge: a forwarded request carried replay.'.$field.' outside a replay copy; ignored');
                }
            }
        }

        parse_str($query, $parameters);
        $forwarded = $request->duplicate($parameters, null, null, null, null, $server);
        $forwarded->attributes->set(self::FORWARDED_ATTRIBUTE, true);

        return $forwarded;
    }
}
