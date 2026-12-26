<?php

declare(strict_types=1);

namespace Cognate\Bridge;

use Illuminate\Contracts\Auth\Authenticatable;
use Illuminate\Contracts\Config\Repository as Config;
use Illuminate\Contracts\Container\Container;
use Illuminate\Session\CookieSessionHandler;
use Illuminate\Session\SessionManager;
use Illuminate\Session\Store;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\Date;
use Symfony\Component\HttpFoundation\Cookie;
use Symfony\Component\HttpFoundation\InputBag;
use Throwable;

/**
 * `POST /_cognate-bridge/session/write`: writes the PHP app's session for the cookies a browser sent to
 * the Rust app, the way the PHP route the Rust handler replaces would have (`session_write`,
 * docs/bridge.md).
 *
 * Input: `{"cookies": {name: value}, "ops": [op, ...]}`, each op one of
 * `{"op": "put", "key", "value"}`, `{"op": "forget", "keys": [..]}`,
 * `{"op": "regenerate", "destroy": bool}`, `{"op": "migrate", "destroy": bool}`,
 * `{"op": "intended", "url"}` and `{"op": "pull_intended"}` (what `redirect()->guest()` keeps and
 * `redirect()->intended()` takes: `url.intended`, the framework's own key),
 * `{"op": "remembered", "kept", "login": bool}`, only first in a close: what the touch left of a remembered
 * visitor's session (SessionToucher's `login: "later"`). With `login` the page asked who is logged in, and
 * the remember-me cookie, which PHP checks again, logs that user in. A session another request has moved
 * meanwhile is as the touch saw it, as PHP's own is; one that a logout ended stays empty.
 * `{"op": "flash", "values": {key: value}}`, `{"op": "input", "values": {..}}` and
 * `{"op": "errors", "bag": name, "values": {field: [text]}}` (SessionFlash; an `input` with `"refused":
 * [name]` is a refused form's: those names are left out of it already, and the exception handler's others
 * are here), in the order the PHP code
 * makes them. The answer: `{"cookie": null | {"name", "header"}}`,
 * with the session's `id` and `token` when it closes one.
 *
 * - **Closing** (`close: true`): the one save at the end of a request whose touch held the session
 *   (SessionToucher). `ops` may be empty, and `previous` (`null` or `{"url", "route"}`) is kept as
 *   `storeCurrentUrl` does after the action. The flash ages here, once; with `flash_seen`, the names
 *   the touch answered, only that: what another request flashed since stays for its page.
 *
 * - **Allow list.** Every key a `put` or `forget` names must be listed, exactly, in
 *   `cognate-bridge.session.keys` (the keys the generator proved from the PHP code). One that
 *   isn't refuses the whole write, `403 session_key_not_allowed`, before anything is written, and
 *   is logged. There is no pattern and no wildcard.
 * - **Values.** Only null, booleans, numbers, text and lists and maps of those (what
 *   `json_decode(.., true)` gives), at most `cognate-bridge.session.max_value` bytes each as JSON; a
 *   close, which comes after the action, has no limit but the body's.
 *   The body was decoded after the signature was checked (VerifyBridgeRequest).
 * - **Which session.** The one the browser's session cookie names (decrypted with the app's own
 *   EncryptCookies when it arrives encrypted), never an ID from the body. Without one, a write
 *   that only forgets changes nothing (PHP's session for that request would have been a new,
 *   empty one), and any other write starts a new session, as `StartSession` would.
 * - **Saved once**, as `StartSession` saves it after the action (`Store::save()`, which ages the
 *   flash data like any PHP request). When the session's ID changed (`regenerate()`,
 *   `migrate()`, a new session), the answer has the cookie `StartSession::addCookieToResponse()`
 *   would set, with the plain ID: the Rust app's `EncryptCookies` encrypts it as PHP's does.
 *
 * The cookie session driver keeps the data in the cookie itself, which this endpoint doesn't
 * write: `500 session_driver_unsupported`.
 */
final class SessionWriter
{
    public function __construct(
        private readonly Container $app,
        private readonly Config $config,
    ) {
    }

    /**
     * @param  array<string, mixed>  $input
     * @return array{cookie: array{name: string, header: string}|null, id?: string, token?: string|null}
     */
    public function write(array $input): array
    {
        $cookies = BrowserCookies::fromInput($input);
        $visitor = SessionVisitor::request($input['client'] ?? null);
        $close = $input['close'] ?? false;
        if (! is_bool($close) || (! $close && isset($input['previous']))) {
            throw BridgeException::badRequest('`close` must be true or false, and `previous` comes only with it.');
        }
        $visitor = SessionVisitor::remembering($this->app, $visitor, $cookies);
        $previous = SessionToucher::previous($input['previous'] ?? null);
        $seen = $input['flash_seen'] ?? null;
        if ($seen !== null && (! $close || ! self::texts($seen))) {
            throw BridgeException::badRequest('`flash_seen` must be a list of text, and comes only with `close`.');
        }
        $flash = new SessionFlash($this->config);
        $ops = $close && ($input['ops'] ?? null) === [] ? [] : $this->ops($input['ops'] ?? null, $flash, $close);

        /** @var SessionManager $manager */
        $manager = $this->app->make('session');
        $store = clone $manager->driver();
        if ($store->getHandler() instanceof CookieSessionHandler) {
            throw new BridgeException(500, 'session_driver_unsupported', 'The cookie session driver keeps the session in the cookie, which the bridge does not write.');
        }

        $name = $store->getName();
        $decrypted = isset($cookies[$name]) ? BrowserCookies::decrypt($this->app, [$name => $cookies[$name]]) : [];
        $id = $decrypted[$name] ?? null;
        $id = is_string($id) && $store->isValidId($id) ? $id : null;

        $forgetOnly = array_reduce($ops, static fn (bool $all, array $op): bool => $all && $op['op'] === 'forget', true);
        if ($id === null && $forgetOnly && ! $close) {
            return ['cookie' => null];
        }

        $store->flush();
        $store->setId($id);
        $remembered = ($ops[0]['op'] ?? null) === 'remembered' ? array_shift($ops) : null;
        $login = new SessionLogin($this->app, $this->config);
        $kept = $remembered === null ? null : $login->kept($remembered['kept'], $id, $visitor);
        $guard = $kept === null ? null : $login->guard($kept['guard']);
        // Store::loadSession() lays what the store has over this one, so it stays only where there is none.
        $store->put('_token', '');
        $store->start();
        $who = $kept === null ? null : $login->remembered($store, $kept['guard'], $guard, $visitor);
        if ($guard !== null && $who instanceof Authenticatable && $login->refuses($guard, $who, $visitor)) {
            // The password changed since the touch: nobody is logged in, by the save neither.
            $who = null;
            $visitor = clone $visitor;
            $visitor->cookies = new InputBag;
        }
        if ($store->token() === '') {
            $store->regenerateToken();
        }
        // The token says whether this is the session the touch held: a new one under its ID has another.
        if ($kept !== null && $who instanceof Authenticatable && $store->token() !== $kept['held']) {
            $login->restore($store, $kept);
        }
        if ($seen !== null) {
            SessionFlash::keepUnseen($store, $seen);
        }
        if ($kept !== null && $guard !== null && $remembered['login'] && $who instanceof Authenticatable) {
            $login->enter($store, $kept['guard'], $guard, $who, $kept['token']);
        }
        foreach ($ops as $op) {
            match ($op['op']) {
                'put' => $store->put($op['key'], $op['value']),
                'forget' => $store->forget($op['keys']),
                'regenerate' => $store->regenerate($op['destroy']),
                'migrate' => $store->migrate($op['destroy']),
                'intended' => $store->put('url.intended', $op['url']),
                'pull_intended' => $store->forget('url.intended'),
                default => $flash->write($store, $op),
            };
        }
        if ($previous !== null) {
            SessionToucher::keepPrevious($store, $previous);
        }
        // Before the save, as StartSession sets the cookie: see SessionToucher.
        $at = $store->getId();
        $left = ! $close ? [] : ['id' => $at, 'token' => is_string($store->token()) ? $store->token() : null];
        $cookie = $at === $id ? null : ['name' => $name, 'header' => (string) $this->cookie($store)];
        SessionVisitor::save($this->app, $store, $visitor);

        return ['cookie' => $cookie] + $left;
    }

    /**
     * The ops, checked against the allow list and the value rules before anything is written.
     *
     * @return list<array{op: string, kept?: string, login?: bool, url?: string, key?: string, value?: mixed, keys?: list<string>, destroy?: bool, values?: array<array-key, mixed>, bag?: string}>
     */
    private function ops(mixed $ops, SessionFlash $flash, bool $close): array
    {
        if (! is_array($ops) || ! array_is_list($ops) || $ops === []) {
            throw BridgeException::badRequest('`ops` must be a non-empty list of session writes.');
        }
        $max = (int) $this->config->get('cognate-bridge.session.max_value', 16384);
        $out = [];
        foreach ($ops as $i => $op) {
            if (! is_array($op) || ! is_string($op['op'] ?? null)) {
                throw BridgeException::badRequest("`ops[{$i}]` must be an object with `op`.");
            }
            if (($flashed = $flash->op($op, $i, $close)) !== null) {
                $out[] = $flashed;

                continue;
            }
            switch ($op['op']) {
                case 'put':
                    if (! is_string($op['key'] ?? null) || ! array_key_exists('value', $op)) {
                        throw BridgeException::badRequest("`ops[{$i}]`: a put takes `key` and `value`.");
                    }
                    $this->allow($op['key']);
                    if (! self::plain($op['value'], 0)) {
                        throw BridgeException::badRequest("`ops[{$i}].value` must be null, a boolean, a number, text, or a list or map of those.");
                    }
                    if (! $close && strlen((string) json_encode($op['value'])) > $max) {
                        throw new BridgeException(413, 'session_value_too_large', "`ops[{$i}].value` is larger than cognate-bridge.session.max_value.");
                    }
                    $out[] = ['op' => 'put', 'key' => $op['key'], 'value' => $op['value']];
                    break;
                case 'forget':
                    $keys = $op['keys'] ?? null;
                    if (! is_array($keys) || ! array_is_list($keys) || $keys === [] || array_filter($keys, 'is_string') !== $keys) {
                        throw BridgeException::badRequest("`ops[{$i}]`: a forget takes `keys`, a list of text.");
                    }
                    foreach ($keys as $key) {
                        $this->allow($key);
                    }
                    $out[] = ['op' => 'forget', 'keys' => $keys];
                    break;
                case 'regenerate':
                case 'migrate':
                    if (! is_bool($op['destroy'] ?? false)) {
                        throw BridgeException::badRequest("`ops[{$i}].destroy` must be a boolean.");
                    }
                    $out[] = ['op' => $op['op'], 'destroy' => (bool) ($op['destroy'] ?? false)];
                    break;
                case 'intended':
                    if (! is_string($op['url'] ?? null) || $op['url'] === '') {
                        throw BridgeException::badRequest("`ops[{$i}]`: an intended takes `url`, text.");
                    }
                    $out[] = ['op' => 'intended', 'url' => $op['url']];
                    break;
                case 'remembered':
                    if (! $close || $i !== 0 || ! is_string($op['kept'] ?? null) || ! is_bool($op['login'] ?? null)) {
                        throw BridgeException::badRequest("`ops[{$i}]`: a remembered takes `kept` and `login`, and comes only first, with `close`.");
                    }
                    $out[] = ['op' => 'remembered', 'kept' => $op['kept'], 'login' => $op['login']];
                    break;
                case 'pull_intended':
                    $out[] = ['op' => 'pull_intended'];
                    break;
                default:
                    throw BridgeException::badRequest("`ops[{$i}].op` must be put, forget, regenerate, migrate, intended, pull_intended, remembered, flash, input or errors.");
            }
        }

        return $out;
    }

    /** @phpstan-assert-if-true list<string> $list */
    public static function texts(mixed $list): bool
    {
        return is_array($list) && array_is_list($list) && array_filter($list, 'is_string') === $list;
    }

    /** Refuses a key a `put` or `forget` may not name. */
    public function allow(string $key): void
    {
        if (in_array($key, (array) $this->config->get('cognate-bridge.session.keys', []), true)) {
            return;
        }
        try {
            $this->app->make('log')->warning('cognate bridge: session/write refused a key that cognate-bridge.session.keys does not list', ['key' => mb_strimwidth($key, 0, 120, '...')]);
        } catch (Throwable) {
        }

        throw BridgeException::forbidden('session_key_not_allowed', 'A session key is not listed in cognate-bridge.session.keys.');
    }

    public static function plain(mixed $value, int $depth): bool
    {
        if ($value === null || is_bool($value) || is_int($value) || is_float($value) || is_string($value)) {
            return true;
        }
        if (! is_array($value) || $depth >= 512) {
            return false;
        }
        foreach ($value as $item) {
            if (! self::plain($item, $depth + 1)) {
                return false;
            }
        }

        return true;
    }

    /**
     * The cookie `StartSession::addCookieToResponse()` sets for the session (Laravel 13), with the
     * plain session ID.
     */
    private function cookie(Store $store): Cookie
    {
        $config = (array) $this->config->get('session', []);
        $expires = ($config['expire_on_close'] ?? false)
            ? 0
            : Date::instance(Carbon::now()->addSeconds(((int) ($config['lifetime'] ?? 0)) * 60));

        return new Cookie(
            $store->getName(),
            $store->getId(),
            $expires,
            $config['path'] ?? '/',
            $config['domain'] ?? null,
            $config['secure'] ?? null,
            $config['http_only'] ?? true,
            false,
            $config['same_site'] ?? null,
            $config['partitioned'] ?? false,
        );
    }
}
