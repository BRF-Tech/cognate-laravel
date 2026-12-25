<?php

declare(strict_types=1);

namespace Cognate\Bridge;

use Illuminate\Contracts\Config\Repository as Config;
use Illuminate\Contracts\Container\Container;
use Illuminate\Session\CookieSessionHandler;
use Illuminate\Session\SessionManager;
use Illuminate\Session\Store;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\Date;
use Symfony\Component\HttpFoundation\Cookie;
use Throwable;

/**
 * `POST /_cognate-bridge/session/write`: writes the PHP app's session for the cookies a browser sent to
 * the Rust app, the way the PHP route the Rust handler replaces would have (`session_write`,
 * docs/bridge.md).
 *
 * Input: `{"cookies": {name: value}, "ops": [op, ...]}`, each op one of
 * `{"op": "put", "key", "value"}`, `{"op": "forget", "keys": [..]}`,
 * `{"op": "regenerate", "destroy": bool}` and `{"op": "migrate", "destroy": bool}`, in the order
 * the PHP code makes them. The answer: `{"cookie": null | {"name", "header"}}`.
 *
 * - **Allow list.** Every key a `put` or `forget` names must be listed, exactly, in
 *   `cognate-bridge.session.keys` (the keys the generator proved from the PHP code). One that
 *   isn't refuses the whole write, `403 session_key_not_allowed`, before anything is written, and
 *   is logged. There is no pattern and no wildcard.
 * - **Values.** Only null, booleans, numbers, text and lists and maps of those (what
 *   `json_decode(.., true)` gives), at most `cognate-bridge.session.max_value` bytes each as JSON.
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
     * @return array{cookie: array{name: string, header: string}|null}
     */
    public function write(array $input): array
    {
        $cookies = BrowserCookies::fromInput($input);
        $visitor = SessionVisitor::request($input['client'] ?? null);
        $ops = $this->ops($input['ops'] ?? null);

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
        if ($id === null && $forgetOnly) {
            return ['cookie' => null];
        }

        $store->flush();
        $store->setId($id);
        $store->start();
        foreach ($ops as $op) {
            match ($op['op']) {
                'put' => $store->put($op['key'], $op['value']),
                'forget' => $store->forget($op['keys']),
                'regenerate' => $store->regenerate($op['destroy']),
                'migrate' => $store->migrate($op['destroy']),
            };
        }
        SessionVisitor::save($this->app, $store, $visitor);

        if ($store->getId() === $id) {
            return ['cookie' => null];
        }

        return ['cookie' => ['name' => $name, 'header' => (string) $this->cookie($store)]];
    }

    /**
     * The ops, checked against the allow list and the value rules before anything is written.
     *
     * @return list<array{op: string, key?: string, value?: mixed, keys?: list<string>, destroy?: bool}>
     */
    private function ops(mixed $ops): array
    {
        if (! is_array($ops) || ! array_is_list($ops) || $ops === []) {
            throw BridgeException::badRequest('`ops` must be a non-empty list of session writes.');
        }
        if (count($ops) > 100) {
            throw BridgeException::badRequest('`ops` holds more than 100 writes.');
        }
        $allowed = array_values(array_filter((array) $this->config->get('cognate-bridge.session.keys', []), 'is_string'));
        $max = (int) $this->config->get('cognate-bridge.session.max_value', 16384);
        $out = [];
        foreach ($ops as $i => $op) {
            if (! is_array($op) || ! is_string($op['op'] ?? null)) {
                throw BridgeException::badRequest("`ops[{$i}]` must be an object with `op`.");
            }
            switch ($op['op']) {
                case 'put':
                    if (! is_string($op['key'] ?? null) || ! array_key_exists('value', $op)) {
                        throw BridgeException::badRequest("`ops[{$i}]`: a put takes `key` and `value`.");
                    }
                    $this->allow($op['key'], $allowed);
                    if (! self::plain($op['value'], 0)) {
                        throw BridgeException::badRequest("`ops[{$i}].value` must be null, a boolean, a number, text, or a list or map of those.");
                    }
                    if (strlen((string) json_encode($op['value'])) > $max) {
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
                        $this->allow($key, $allowed);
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
                default:
                    throw BridgeException::badRequest("`ops[{$i}].op` must be put, forget, regenerate or migrate.");
            }
        }

        return $out;
    }

    /**
     * @param  list<string>  $allowed
     */
    private function allow(string $key, array $allowed): void
    {
        if (in_array($key, $allowed, true)) {
            return;
        }
        try {
            $this->app->make('log')->warning('cognate bridge: session/write refused a key that cognate-bridge.session.keys does not list', ['key' => mb_strimwidth($key, 0, 120, '...')]);
        } catch (Throwable) {
        }

        throw BridgeException::forbidden('session_key_not_allowed', 'A session key is not listed in cognate-bridge.session.keys.');
    }

    private static function plain(mixed $value, int $depth): bool
    {
        if ($value === null || is_bool($value) || is_int($value) || is_float($value) || is_string($value)) {
            return true;
        }
        if (! is_array($value) || $depth >= 16) {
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
