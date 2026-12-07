<?php

declare(strict_types=1);

namespace Cognate\Bridge\Context;

use Closure;
use Illuminate\Contracts\Config\Repository as Config;
use Illuminate\Contracts\Container\Container;
use Cognate\Bridge\BridgeException;
use Throwable;

/**
 * The contexts listed in `cognate-bridge.contexts`, and the ones the current request entered.
 *
 * Calls name their contexts as `{"tenant": "acme"}`. They are entered in name order before the
 * method runs and left in reverse order afterwards, whatever happened. A context left entered by
 * an earlier request in the same worker (a request that died before leaving) is left first.
 */
final class Contexts
{
    private const NAME = '/^[a-z][a-z0-9_]{0,31}$/';

    private const ID = '/^[A-Za-z0-9_.:@-]{1,191}$/';

    /** Data keys that could carry a credential: never sent to Rust, whatever an initializer says. */
    private const SECRET_KEY = '/pass|secret|token|credential|dsn|url|user|host|port|key$/i';

    /** @var list<ContextInitializer> */
    private array $entered = [];

    public function __construct(
        private readonly Container $app,
        private readonly Config $config,
    ) {
    }

    /**
     * Finds a context: `['name' => ..., 'id' => ..., 'data' => [...]]`, or null.
     *
     * @return array{name: string, id: string, data: array<string, scalar|null>|object}|null
     */
    public function resolve(string $name, string $by, string $value): ?array
    {
        if (! preg_match('/^[a-z][a-z0-9_]{0,31}$/', $by)) {
            throw new BridgeException(422, 'invalid_context', 'The context key must be lowercase letters, digits and underscores.');
        }
        if ($value === '' || strlen($value) > 1024) {
            throw new BridgeException(422, 'invalid_context', 'The context value must be 1 to 1024 bytes.');
        }

        [$initializer, $resolvers] = $this->definition($name);
        if (isset($resolvers[$by])) {
            $resolver = $this->app->make($resolvers[$by]);
            if (! $resolver instanceof ContextResolver) {
                throw new BridgeException(500, 'bridge_misconfigured', "The `{$name}` context's `{$by}` resolver doesn't implement ContextResolver.");
            }
            $id = $resolver->resolve($value);
        } else {
            $id = $initializer->resolve($by, $value);
        }
        if ($id === null) {
            return null;
        }
        if (! preg_match(self::ID, $id)) {
            throw new BridgeException(500, 'bridge_misconfigured', "The `{$name}` context's ID can't cross the bridge.");
        }

        try {
            $data = $this->publicData($initializer->describe($id));
        } catch (ContextNotFound) {
            return null;
        }

        return ['name' => $name, 'id' => $id, 'data' => $data === [] ? new \stdClass : $data];
    }

    /**
     * Runs `$callback` in `$contexts` (name => ID), leaving them afterwards.
     *
     * @param  array<array-key, mixed>  $contexts
     */
    public function run(array $contexts, Closure $callback): mixed
    {
        $this->enter($contexts);
        try {
            return $callback();
        } finally {
            $this->leaveAll();
        }
    }

    /**
     * Enters `$contexts` (name => ID), in name order. When one fails, the ones already entered
     * are left before the error is thrown.
     *
     * @param  array<array-key, mixed>  $contexts
     */
    public function enter(array $contexts): void
    {
        $this->leaveAll();
        $contexts = self::validate($contexts);
        ksort($contexts, SORT_STRING);
        foreach ($contexts as $name => $id) {
            [$initializer] = $this->definition($name);
            try {
                $initializer->enter($id);
            } catch (ContextNotFound) {
                $this->leaveAll();
                throw new BridgeException(404, 'context_not_found', "The `{$name}` context has no such ID.");
            } catch (Throwable $e) {
                $this->leaveAll();
                throw $e;
            }
            $this->entered[] = $initializer;
        }
    }

    /**
     * Leaves every entered context, last entered first. A failure to leave one doesn't stop the
     * others from being left.
     */
    public function leaveAll(): void
    {
        $failure = null;
        while (($initializer = array_pop($this->entered)) !== null) {
            try {
                $initializer->leave();
            } catch (Throwable $e) {
                $failure ??= $e;
            }
        }
        if ($failure !== null) {
            throw $failure;
        }
    }

    /**
     * Checks the shape of a call's `context`: an object of context names and IDs.
     *
     * @param  array<array-key, mixed>  $contexts
     * @return array<string, string>
     */
    public static function validate(array $contexts): array
    {
        if ($contexts !== [] && array_is_list($contexts)) {
            throw new BridgeException(422, 'invalid_context', '`context` must be an object of context names and IDs.');
        }
        $valid = [];
        foreach ($contexts as $name => $id) {
            if (! is_string($name) || ! preg_match(self::NAME, $name) || ! is_string($id) || ! preg_match(self::ID, $id)) {
                throw new BridgeException(422, 'invalid_context', '`context` must map context names (lowercase) to IDs (letters, digits, `_.:@-`).');
            }
            $valid[$name] = $id;
        }

        return $valid;
    }

    /**
     * @return array{0: ContextInitializer, 1: array<string, class-string>}
     */
    private function definition(string $name): array
    {
        $definition = $this->config->get('cognate-bridge.contexts.'.$name);
        if (! preg_match(self::NAME, $name) || $definition === null) {
            throw new BridgeException(404, 'context_unknown', 'No context with this name is listed in cognate-bridge.contexts.');
        }
        $class = is_array($definition) ? ($definition['initializer'] ?? null) : $definition;
        $resolvers = is_array($definition) ? (array) ($definition['resolvers'] ?? []) : [];
        $initializer = is_string($class) ? $this->app->make($class) : null;
        if (! $initializer instanceof ContextInitializer) {
            throw new BridgeException(500, 'bridge_misconfigured', "The `{$name}` context's initializer doesn't implement ContextInitializer.");
        }

        return [$initializer, $resolvers];
    }

    /**
     * @param  array<array-key, mixed>  $data
     * @return array<string, scalar|null>
     */
    private function publicData(array $data): array
    {
        $public = [];
        foreach ($data as $key => $value) {
            if (! is_string($key) || preg_match(self::SECRET_KEY, $key)) {
                continue;
            }
            if ($value === null || is_scalar($value)) {
                $public[$key] = $value;
            }
        }

        return $public;
    }
}
