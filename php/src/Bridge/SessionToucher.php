<?php

declare(strict_types=1);

namespace Cognate\Bridge;

use Illuminate\Contracts\Config\Repository as Config;
use Illuminate\Contracts\Container\Container;
use Illuminate\Http\Request;
use Illuminate\Session\CookieSessionHandler;
use Illuminate\Session\SessionManager;
use Illuminate\Session\Store;
use Symfony\Component\HttpFoundation\InputBag;
use Throwable;

/**
 * `POST /_cognate-bridge/session/touch`: what Laravel's `StartSession` does to the PHP session on every
 * request of the `web` group, for a request the Rust app answers (php-session-csrf, docs/bridge.md).
 *
 * Input: `{"cookies": {name: value}, "previous": null | {"url", "route"}, "peek_flash"?: bool,
 * "flash"?: [key, ...], "hold"?: bool, "hold_for"?: ["flash" | "previous", ...], "writes"?: [key, ...], "flashes"?: [key, ...], "intended"?: url,
 * "read_previous"?: bool, "read_intended"?: bool, "login"?: "now" | "later"}`.
 * The answer: `{"id", "token", "started", "config", "xsrf", "flash_consumed", "flash_pending"}`,
 * with `user`, `flash`, `previous_url` and `intended_url` when they are asked for, and nothing else of the session.
 *
 * - **Which session.** The one the browser's session cookie names (decrypted with the app's own
 *   EncryptCookies when it arrives encrypted), never an ID from the body; without a valid one, a
 *   new session, as `StartSession::getSession()` and `Store::setId()` give
 *   (Laravel 13.45 `Session/Middleware/StartSession.php:156-161`, `Session/Store.php:98-107`: the
 *   CSRF token is made when the session has none).
 * - **Touched**, as `StartSession` does after the action: the garbage collection lottery
 *   (`StartSession.php:169-190`), the previous URL and route name when the Rust app says PHP
 *   would store them (`storeCurrentUrl`, `:199-213`), then `Store::save()` (`saveSession`,
 *   `:245-251`), which writes the session again: the database handler's `last_activity`, the file
 *   handler's file, so the session lives on as long as the browser keeps using it.
 * - **The answer** has the session's ID and CSRF token (the Rust app sets the session cookie and
 *   `XSRF-TOKEN` from them, `StartSession.php:221-236` and
 *   `Foundation/Http/Middleware/PreventRequestForgery.php:239-252`, and checks the request's
 *   token like `PreventRequestForgery::handle`, `:95-112`, with the CSRF configuration the
 *   generator read from the app's code), whether the session is new, the session cookie's
 *   settings and whether the `web` group's CSRF middleware adds the `XSRF-TOKEN` cookie
 *   (`shouldAddXsrfTokenCookie`, `:203-210`), and whether the session held a flash for this
 *   request (`flash_consumed`: `_flash.old` wasn't empty), which the save ages as PHP's does, so
 *   a Rust page that may show it fails closed. No other session attribute leaves PHP, and
 *   nothing else of the CSRF middleware's configuration.
 * - **Peeking** (`peek_flash: true`, sent only for a request the connector holds and can replay
 *   to PHP, on a route that may show the flash; docs/connector.md): when the session holds a flash
 *   for this request, the touch stops before it changes anything (no garbage collection, no
 *   previous URL, no save, so the flash isn't aged) and answers `flash_pending: true`. The Rust
 *   app then asks the connector to send the request to PHP, which shows the flash and ages it as
 *   it always does. Without a flash, a peek touches the session as usual.
 * - **No session driver** (`session.driver` null): `StartSession` does nothing and sets no cookie
 *   (`:52-54`, `:292-297`), so the answer is `{"id": null, "token": null, "started": false,
 *   "config": null, "xsrf": false, "flash_consumed": false, "flash_pending": false}`.
 *
 * - **Who is logged in** (`user`: a guard's name; `client` must come with it): the answer also has
 *   `user`, what the session says about that guard (SessionLogin), so a page needs one call instead
 *   of a touch and `auth/user`. With `end: true` a session whose password hash is no longer its
 *   user's is ended first (`user.ended`), and keeps `intended`, the page the visitor asked for, as
 *   `redirect()->guest()` does; `user.forget` then names the remember-me cookie PHP deletes with it, when the browser sent one.
 *   Without `end`, `intended` is kept in the same way for a visitor who is certainly a guest (`user.id`
 *   null and `user.ask` false), and `intended_kept` says so: the page needs a login, and its answer is
 *   that redirect. A held session keeps nothing here.
 *   Without `user` nothing of this is read or answered.
 * - **Where a redirect goes** (`read_previous`, `read_intended`): the answer has `previous_url`, the last page the
 *   session saw before this request (`url()->previous()` without a `Referer`), and `intended_url`, the page a
 *   guest was sent to the login from. An empty text where the session has none.
 * - **The flash itself** (`flash`: the keys the page reads, SessionFlash): the answer has `flash`, those of
 *   them this request was flashed. An object, or a value kept without a flash, can't leave PHP: then
 *   nothing is told, and the answer is the one of a pending or consumed flash the page can't show.
 * - **Held** (`hold: true`, for a request that may write the session): the session is opened and answered,
 *   and nothing is saved. `session/write` with `close` saves it once after the action, as `StartSession`
 *   does. A session the store has nothing of, or without a token, is saved at once: nobody else could
 *   carry its token to that write. A flash it has, and its previous page, stay for that write. `writes` and `flashes` are the keys the request may put or forget, and
 *   flash: one that isn't listed is refused here, `403`, before the action has done anything. The answer
 *   has `flash_seen`, the names of what this request was flashed, which the close gives back.
 *
 * - **Held for what is there** (`hold_for`, only with `hold`): for a page that writes nothing, and may still
 *   leave the request to PHP. It names what PHP would miss then: `flash`, one that waits for this request
 *   or was left for the next, and `previous`, the page before this one, when saving this one's address would put
 *   another in its place. Where the session has none of them (or is new, and PHP won't get its cookie), it is
 *   saved here as without `hold`, and the answer has `released: true`: no close follows. A visitor whose
 *   remember-me cookie this endpoint can't judge keeps the session held.
 *
 * - **A remembered visitor** (`login`, only with `user`): a remember-me cookie logs its user in when the page
 *   first asks who is logged in, and not on a page that never does. `now` is for a page that certainly
 *   asks and only reads: PHP logs the user in here (SessionLogin::enter), and the answer has the new session.
 *   `later` is for any other: a session whose cookie would log a user in is held, asked or not. The answer
 *   has `held: true`, that user in `user`, and `next_token`, which a form printed after the question
 *   carries, and `kept`, which the close takes back in the op `remembered` and logs in with. A cookie that logs nobody in is a guest.
 *
 * The cookie session driver keeps the data in the cookie itself, which this endpoint doesn't
 * write: `500 session_driver_unsupported`, as `session/write` answers.
 */
final class SessionToucher
{
    /**
     * The `web` group's CSRF middleware under each Laravel version's name: Laravel 13's
     * `PreventRequestForgery` (its old names `ValidateCsrfToken` and `VerifyCsrfToken` extend it),
     * Laravel 12's `ValidateCsrfToken` and `VerifyCsrfToken`. Named as text: a class the installed
     * version doesn't have is never loaded.
     */
    private const CSRF_MIDDLEWARE = [
        'Illuminate\\Foundation\\Http\\Middleware\\PreventRequestForgery',
        'Illuminate\\Foundation\\Http\\Middleware\\ValidateCsrfToken',
        'Illuminate\\Foundation\\Http\\Middleware\\VerifyCsrfToken',
    ];

    /** What `hold_for` may name. */
    private const HOLD_FOR = ['flash', 'previous'];

    /** In the place of a token while the session is read; no token has this form. */
    private const NO_TOKEN = 'none';

    public function __construct(
        private readonly Container $app,
        private readonly Config $config,
    ) {
    }

    /**
     * @param  array<string, mixed>  $input
     * @return array{flash_seen?: list<string>, released?: bool, held?: bool, next_token?: string, kept?: string, previous_url?: string, intended_url?: string, intended_kept?: bool, user?: array{id: int|string|null, ask: bool, password: array{hash: string, mac: bool}|null, ended?: bool, forget?: string|null}, flash?: object, id: string|null, token: string|null, started: bool, config: array<string, mixed>|null, xsrf: bool, flash_consumed: bool, flash_pending: bool}
     */
    public function touch(array $input): array
    {
        $cookies = BrowserCookies::fromInput($input);
        $visitor = SessionVisitor::request($input['client'] ?? null);
        $previous = self::previous($input['previous'] ?? null);
        $peek = array_key_exists('peek_flash', $input) ? $input['peek_flash'] : false;
        if (! is_bool($peek)) {
            throw BridgeException::badRequest('`peek_flash` must be true or false.');
        }
        $hold = $input['hold'] ?? false;
        if (! is_bool($hold)) {
            throw BridgeException::badRequest('`hold` must be true or false.');
        }
        $for = $input['hold_for'] ?? [];
        if (! is_array($for) || ! array_is_list($for) || ($for !== [] && ! $hold) || array_filter($for, static fn ($what) => ! in_array($what, self::HOLD_FOR, true)) !== []) {
            throw BridgeException::badRequest('`hold_for` must be a list of "flash" and "previous", and comes only with `hold`.');
        }
        foreach (['read_previous', 'read_intended'] as $read) {
            if (! is_bool($input[$read] ?? false)) {
                throw BridgeException::badRequest("`{$read}` must be true or false.");
            }
        }
        $intended = $input['intended'] ?? null;
        if ($intended !== null && (! is_string($intended) || strlen($intended) > 8192)) {
            throw BridgeException::badRequest('`intended` must be null or a URL of at most 8192 bytes.');
        }
        $flashes = new SessionFlash($this->config);
        $keys = $flashes->asked($input['flash'] ?? null);
        foreach (['writes', 'flashes'] as $list) {
            if (isset($input[$list]) && (! $hold || ! SessionWriter::texts($input[$list]))) {
                throw BridgeException::badRequest("`{$list}` must be a list of session keys, and comes only with `hold`.");
            }
        }
        array_map((new SessionWriter($this->app, $this->config))->allow(...), $input['writes'] ?? []);
        $flashes->allowAll($input['flashes'] ?? []);

        $asked = array_key_exists('user', $input);
        $login = new SessionLogin($this->app, $this->config);
        $end = $input['end'] ?? false;
        if (! is_bool($end) || ($end && ! $asked)) {
            throw BridgeException::badRequest('`end` must be true or false, and true only with `user`.');
        }
        if ($asked && ($input['client'] ?? null) === null) {
            throw BridgeException::badRequest('`user` needs `client`: the visitor whose session it is.');
        }
        $guard = $asked ? $login->guard($input['user']) : null;
        $enter = $input['login'] ?? null;
        if (! in_array($enter, [null, 'now', 'later'], true) || ($enter !== null && ! $asked) || ($enter === 'now' && $hold)) {
            throw BridgeException::badRequest('`login` must be "now" or "later", comes only with `user`, and "now" not with `hold`.');
        }

        $session = (array) $this->config->get('session', []);
        if (($session['driver'] ?? null) === null) {
            return ['id' => null, 'token' => null, 'started' => false, 'config' => null, 'xsrf' => false, 'flash_consumed' => false, 'flash_pending' => false];
        }

        /** @var SessionManager $manager */
        $manager = $this->app->make('session');
        $store = clone $manager->driver();
        if ($store->getHandler() instanceof CookieSessionHandler) {
            throw new BridgeException(500, 'session_driver_unsupported', 'The cookie session driver keeps the session in the cookie, which the bridge does not write.');
        }

        $visitor = SessionVisitor::remembering($this->app, $visitor, $cookies);

        $name = $store->getName();
        $decrypted = isset($cookies[$name]) ? BrowserCookies::decrypt($this->app, [$name => $cookies[$name]]) : [];
        $id = $decrypted[$name] ?? null;
        $id = is_string($id) && $store->isValidId($id) ? $id : null;

        $store->flush();
        $store->setId($id);
        // Store::loadSession() lays what the store has over this one, so it stays only where there is none.
        $store->put('_token', self::NO_TOKEN);
        $store->start();
        $fresh = $store->token() === self::NO_TOKEN;
        if ($fresh) {
            $store->regenerateToken();
        }
        // A session under an ID no browser has yet: what is saved now, a request PHP answers instead never sees.
        // Not one whose data has expired: its ID stays the browser's. `session()->flush()` leaves a session
        // without a token that still has the page before this one and what the redirect flashed.
        $bare = $fresh && $store->getId() !== $id && (array) $store->get('_flash', []) === [] && $store->previousUrl() === null;
        // What the previous request flashed for this one (`_flash.old`): the save below ages it
        // as PHP's StartSession does (Store::save, Store.php:181-185), so this request consumes
        // it. The Rust page can't show it (no session value leaves PHP): `flash_consumed` tells
        // it, and a page that may show it answers an explicit error instead (php-session-csrf, fail closed).
        $flash = $store->get('_flash.old', []);
        // Peeking: a flash is pending, so nothing is changed and PHP answers the request instead
        // (the connector replays it there). The session isn't new: the browser's cookie named it.
        $told = $keys === null ? null : $flashes->read($store, $keys);
        $consumed = (is_array($flash) && $flash !== []) || ($keys !== null && $told === null);
        if ($peek && $consumed && $told === null) {
            return [
                'id' => null,
                'token' => null,
                'started' => false,
                'config' => null,
                'xsrf' => false,
                'flash_consumed' => false,
                'flash_pending' => true,
            ];
        }

        // Before this request's own URL is kept, and before the session is ended.
        $urls = [];
        if ($input['read_previous'] ?? false) {
            $urls['previous_url'] = is_string($url = $store->previousUrl()) ? $url : '';
        }
        if ($input['read_intended'] ?? false) {
            $urls['intended_url'] = is_string($url = $store->get('url.intended')) ? $url : '';
        }

        $lottery = $session['lottery'] ?? [2, 100];
        if (is_array($lottery) && count($lottery) === 2 && random_int(1, max(1, (int) $lottery[1])) <= (int) $lottery[0]) {
            $store->getHandler()->gc(((int) ($session['lifetime'] ?? 0)) * 60);
            if ($fresh) {
                // The database handler takes the expired row it read for one it can update, and that row is
                // gone now: the save looks again. Not for a session that was read: when its row is gone, it
                // was logged out meanwhile, and mustn't come back.
                $store->setExists(false);
            }
        }
        $user = null;
        $entered = [];
        $hashed = false;
        $started = $store->getId() !== $id;
        if ($asked) {
            $ended = $end && $login->ends($store, (string) $input['user'], $guard, $visitor);
            $hashed = ! $ended && $login->keepHash($store, (string) $input['user'], $guard);
            $user = $login->read($store, (string) $input['user'], $guard, $cookies);
            if ($ended) {
                $user = ['ended' => true, 'forget' => $guard !== null && isset($cookies[$guard->getRecallerName()]) ? $guard->getRecallerName() : null] + $user;
            }
            if ($ended) {
                // The guard that logged the visitor out finds nobody in the save either.
                $visitor = clone $visitor;
                $visitor->cookies = new InputBag;
            } elseif ($enter !== null && $user['ask'] && $guard !== null && ($who = $login->remembered($store, (string) $input['user'], $guard, $visitor)) !== false) {
                $user = ['id' => $who?->getAuthIdentifier(), 'ask' => false, 'password' => null];
                if ($who !== null && ($hash = $login->outdated($store, (string) $input['user'], $guard, $who, $visitor)) !== null) {
                    // The caller asks again with `end`; until then nobody is logged in.
                    $user['password'] = $hash;
                    $visitor = clone $visitor;
                    $visitor->cookies = new InputBag;
                } elseif ($who !== null && $enter === 'now') {
                    $login->enter($store, (string) $input['user'], $guard, $who);
                } elseif ($who !== null) {
                    $hold = true;
                    $entered = ['held' => true] + $login->keep($store, (string) $input['user'], $guard, $visitor);
                }
            }
        }
        // Held for what isn't there: saved now, as any other page's session. Not where the save itself may
        // still log a remembered visitor in, which PHP would do again.
        $released = $for !== [] && $entered === []
            && ! (($user['ask'] ?? true) && self::hasRecaller($visitor))
            && ($bare || ! self::keepsFor($store, $for, $previous));
        $hold = $hold && ! $released;
        if ($asked && $intended !== null) {
            $guest = ! $end && ! $hold && $user['id'] === null && ! $user['ask'];
            if ($ended || $guest) {
                $store->put('url.intended', $intended);
            }
            $urls['intended_kept'] = $ended || $guest;
        }
        if (! $hold || $bare || ($user['ended'] ?? false)) {
            if ($previous !== null) {
                self::keepPrevious($store, $previous);
            }
            // The answer names the session as the browser's cookie will. The database handler may still log a
            // remembered visitor in during the save, which PHP's own cookie doesn't follow either; a session
            // that is held after this save leaves that to the close.
            $answered = [$store->getId(), $store->token()];
            if ($hold) {
                $visitor = clone $visitor;
                $visitor->cookies = new InputBag;
            }
            SessionVisitor::save($this->app, $store, $visitor);
        } elseif ($hashed || $fresh) {
            // Now and not with the close: the hash is the one of this moment, and nobody else could carry the
            // new token there. The flash stays as it was.
            $copy = clone $store;
            if ($fresh) {
                $visitor = clone $visitor;
                $visitor->cookies = new InputBag;
            }
            SessionFlash::keepUnseen($copy, []);
            SessionVisitor::save($this->app, $copy, $visitor);
        }
        [$at, $token] = $answered ?? [$store->getId(), $store->token()];

        $seen = $hold ? ['flash_seen' => array_values(array_filter((array) $flash, 'is_string'))] : [];

        return $seen + ($released ? ['released' => true] : []) + $entered + $urls + ($user === null ? [] : ['user' => $user]) + ($told === null ? [] : ['flash' => (object) $told]) + [
            'id' => $at,
            'token' => is_string($token) ? $token : null,
            'started' => $started,
            'config' => [
                'cookie' => $name,
                'lifetime' => (int) ($session['lifetime'] ?? 0),
                'expire_on_close' => (bool) ($session['expire_on_close'] ?? false),
                'path' => is_string($session['path'] ?? null) ? $session['path'] : null,
                'domain' => is_string($session['domain'] ?? null) ? $session['domain'] : null,
                'secure' => is_bool($session['secure'] ?? null) ? $session['secure'] : null,
                'http_only' => (bool) ($session['http_only'] ?? true),
                'same_site' => is_string($session['same_site'] ?? null) ? $session['same_site'] : null,
                'partitioned' => (bool) ($session['partitioned'] ?? false),
            ],
            'xsrf' => $this->addsXsrfCookie(),
            'flash_consumed' => $consumed,
            'flash_pending' => false,
        ];
    }

    /**
     * Whether the session has something of `$for` that a save would take from the request PHP may get next.
     *
     * @param  list<string>  $for
     * @param  array{url: string, route: string|null}|null  $previous
     */
    private static function keepsFor(Store $store, array $for, ?array $previous): bool
    {
        if (in_array('flash', $for, true) && ((array) $store->get('_flash.old', []) !== [] || (array) $store->get('_flash.new', []) !== [])) {
            return true;
        }

        return in_array('previous', $for, true) && $previous !== null
            && ($store->previousUrl() !== $previous['url']
                || (method_exists($store, 'previousRoute') && $store->previousRoute() !== $previous['route']));
    }

    /** Whether the browser sent a remember-me cookie, of any guard. */
    private static function hasRecaller(?Request $visitor): bool
    {
        foreach ($visitor?->cookies->keys() ?? [] as $name) {
            if (str_starts_with((string) $name, 'remember_')) {
                return true;
            }
        }

        return false;
    }

    /**
     * The URL and route name `storeCurrentUrl` would keep, when the Rust app sends them.
     *
     * @return array{url: string, route: string|null}|null
     */
    public static function previous(mixed $previous): ?array
    {
        if ($previous === null) {
            return null;
        }
        if (! is_array($previous) || ! is_string($previous['url'] ?? null) || ! (is_string($previous['route'] ?? null) || ($previous['route'] ?? null) === null)) {
            throw BridgeException::badRequest('`previous` must be null or hold `url` (text) and `route` (text or null).');
        }
        if (strlen($previous['url']) > 8192) {
            throw BridgeException::badRequest('`previous.url` is longer than 8192 bytes.');
        }

        return ['url' => $previous['url'], 'route' => $previous['route'] ?? null];
    }

    /**
     * `StartSession::storeCurrentUrl()`.
     *
     * @param  array{url: string, route: string|null}  $previous
     */
    public static function keepPrevious(Store $store, array $previous): void
    {
        $store->setPreviousUrl($previous['url']);
        if (method_exists($store, 'setPreviousRoute')) {
            $store->setPreviousRoute($previous['route']);
        }
    }

    /**
     * Whether the `web` group's CSRF middleware (any of [`self::CSRF_MIDDLEWARE`], or the app's
     * subclass of one) adds the `XSRF-TOKEN` cookie to a response that passed it: its
     * `shouldAddXsrfTokenCookie()` (Laravel 13 `PreventRequestForgery.php:203-210`: not with
     * `originOnly`, not when the app's subclass sets `$addHttpCookie` to false; Laravel 12
     * `VerifyCsrfToken::shouldAddXsrfTokenCookie()`: `$addHttpCookie`). False when the group has
     * none.
     */
    private function addsXsrfCookie(): bool
    {
        try {
            $groups = $this->app->make('router')->getMiddlewareGroups();
        } catch (Throwable) {
            return false;
        }
        foreach ((array) ($groups['web'] ?? []) as $entry) {
            $class = is_string($entry) ? explode(':', $entry, 2)[0] : null;
            if ($class === null || ! class_exists($class) || ! self::isCsrfMiddleware($class)) {
                continue;
            }
            $middleware = $this->app->make($class);

            return method_exists($middleware, 'shouldAddXsrfTokenCookie')
                && (bool) $middleware->shouldAddXsrfTokenCookie();
        }

        return false;
    }

    /**
     * Whether a class is one of the installed version's CSRF middleware or a subclass of one.
     */
    private static function isCsrfMiddleware(string $class): bool
    {
        foreach (self::CSRF_MIDDLEWARE as $csrf) {
            if (class_exists($csrf) && is_a($class, $csrf, true)) {
                return true;
            }
        }

        return false;
    }
}
