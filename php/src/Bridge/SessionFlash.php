<?php

declare(strict_types=1);

namespace Cognate\Bridge;

use Illuminate\Contracts\Config\Repository as Config;
use Illuminate\Contracts\Debug\ExceptionHandler;
use Illuminate\Session\Store;
use Illuminate\Support\Arr;
use Illuminate\Support\MessageBag;
use Illuminate\Support\ViewErrorBag;

/**
 * What one request leaves in the PHP session for the next one: read for a page the generated app shows
 * (`session/touch` with `flash`) and written for a redirect it answers (`session/write`'s `flash`, `input`
 * and `errors`).
 *
 * The old input (`_old_input`) and the validation messages (`errors`) have forms of their own. Every other
 * key must be listed, exactly, in `cognate-bridge.session.flash`: the keys the generator read in the app's code.
 * What logs a visitor in and what the session keeps for itself is never one of them.
 */
final class SessionFlash
{
    public const INPUT = '_old_input';

    public const ERRORS = 'errors';

    public function __construct(private readonly Config $config)
    {
    }

    /**
     * The keys a touch asks for, checked before the session is opened.
     *
     * @return list<string>|null
     */
    public function asked(mixed $keys): ?array
    {
        if ($keys === null) {
            return null;
        }
        if (! is_array($keys) || ! array_is_list($keys) || array_filter($keys, 'is_string') !== $keys) {
            throw BridgeException::badRequest('`flash` must be a list of session keys.');
        }
        foreach ($keys as $key) {
            if ($key !== self::INPUT && $key !== self::ERRORS) {
                $this->allow($key);
            }
        }

        return array_values(array_unique($keys));
    }

    /**
     * The asked keys this request was flashed. Null when one of them holds an object, or a value the
     * session keeps without a flash: neither leaves PHP, and the page mustn't go on without it.
     *
     * @param  list<string>  $keys
     * @return array<string, mixed>|null
     */
    public function read(Store $store, array $keys): ?array
    {
        $flashed = (array) $store->get('_flash.old', []);
        $values = [];
        foreach ($keys as $key) {
            if (! $store->exists($key)) {
                continue;
            }
            if (! in_array($key, $flashed, true)) {
                return null;
            }
            $value = $store->get($key);
            if ($key === self::ERRORS) {
                if (! $value instanceof ViewErrorBag) {
                    return null;
                }
                $value = (object) array_map(static fn ($bag): object => (object) $bag->getMessages(), $value->getBags());
            } elseif (! SessionWriter::plain($value, 0)) {
                return null;
            }
            $values[$key] = $value;
        }

        return $values;
    }

    /**
     * What a held request may flash (`session/touch`'s `flashes`): an unlisted key is refused there.
     *
     * @param  list<string>  $keys
     */
    public function allowAll(array $keys): void
    {
        foreach ($keys as $key) {
            $this->allow($key);
        }
    }

    /**
     * Keeps for the next page what another request flashed after this one's touch: the save ages only
     * what this request was flashed (`$seen`).
     *
     * @param  list<string>  $seen
     */
    public static function keepUnseen(Store $store, array $seen): void
    {
        $old = (array) $store->get('_flash.old', []);
        $late = array_values(array_diff($old, $seen));
        if ($late === []) {
            return;
        }
        $store->put('_flash.old', array_values(array_intersect($old, $seen)));
        $store->put('_flash.new', array_values(array_unique([...(array) $store->get('_flash.new', []), ...$late])));
    }

    /**
     * What the app's exception handler never flashes, by the running app (`Handler::$dontFlash`).
     *
     * @return list<string>
     */
    private function never(): array
    {
        $names = ['current_password', 'password', 'password_confirmation'];
        $handler = app(ExceptionHandler::class);
        if (property_exists($handler, 'dontFlash')) {
            $own = (new \ReflectionProperty($handler, 'dontFlash'))->getValue($handler);
            $names = array_merge($names, array_filter((array) $own, 'is_string'));
        }

        return array_values(array_unique($names));
    }

    /**
     * One write of `session/write`, checked; null for another op. The one save at the end of a request
     * (`$close`) has no limit of its own: PHP has none, and the action has run.
     *
     * @param  array<string, mixed>  $op
     * @return array{op: string, values: array<array-key, mixed>, bag?: string}|null
     */
    public function op(array $op, int $i, bool $close): ?array
    {
        if (! in_array($op['op'], ['flash', 'input', 'errors'], true)) {
            return null;
        }
        $values = $op['values'] ?? null;
        if (! is_array($values) || ! SessionWriter::plain($values, 0)) {
            throw BridgeException::badRequest("`ops[{$i}].values` must be a map of null, booleans, numbers, text and lists or maps of those.");
        }
        if (! $close && strlen((string) json_encode($values)) > (int) $this->config->get('cognate-bridge.session.max_flash', 1048576)) {
            throw new BridgeException(413, 'session_value_too_large', "`ops[{$i}].values` is larger than cognate-bridge.session.max_flash.");
        }
        if ($op['op'] === 'flash') {
            foreach (array_keys($values) as $key) {
                $this->allow((string) $key);
            }
        }
        if ($op['op'] === 'input' && isset($op['refused'])) {
            if (! SessionWriter::texts($op['refused'])) {
                throw BridgeException::badRequest("`ops[{$i}].refused` must be a list of the names left out.");
            }
            // A refused form, as `Handler::invalid()` keeps it. The caller left its names out; leaving one
            // out again could take the path after the key written with the dots.
            $values = Arr::except($values, array_values(array_diff($this->never(), $op['refused'])));
        }
        if ($op['op'] !== 'errors') {
            return ['op' => $op['op'], 'values' => $values];
        }
        $bag = $op['bag'] ?? 'default';
        $texts = static fn (mixed $list): bool => is_array($list) && array_is_list($list) && array_filter($list, 'is_string') === $list;
        if (! is_string($bag) || array_filter($values, $texts) !== $values) {
            throw BridgeException::badRequest("`ops[{$i}]`: the errors are lists of text by field, in a named bag.");
        }

        return ['op' => 'errors', 'values' => $values, 'bag' => $bag];
    }

    /**
     * `RedirectResponse::with()`, `withInput()` and `withErrors()`.
     *
     * @param  array{op: string, values: array<array-key, mixed>, bag?: string}  $op
     */
    public function write(Store $store, array $op): void
    {
        if ($op['op'] === 'flash') {
            foreach ($op['values'] as $key => $value) {
                $store->flash((string) $key, $value);
            }

            return;
        }
        if ($op['op'] === 'input') {
            $store->flashInput($op['values']);

            return;
        }
        $errors = $store->get(self::ERRORS, new ViewErrorBag);
        if (! $errors instanceof ViewErrorBag) {
            $errors = new ViewErrorBag;
        }
        $store->flash(self::ERRORS, $errors->put($op['bag'] ?? 'default', new MessageBag($op['values'])));
    }

    private function allow(string $key): void
    {
        $listed = (array) $this->config->get('cognate-bridge.session.flash', []);
        $own = in_array($key, [self::INPUT, self::ERRORS, 'url'], true) || str_starts_with($key, '_')
            || str_starts_with($key, 'login_') || str_starts_with($key, 'password_hash_');
        if ($own || ! in_array($key, $listed, true)) {
            throw BridgeException::forbidden('session_key_not_allowed', 'A flash key is not listed in cognate-bridge.session.flash.');
        }
    }
}
