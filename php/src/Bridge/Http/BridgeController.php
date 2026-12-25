<?php

declare(strict_types=1);

namespace Cognate\Bridge\Http;

use Illuminate\Auth\Access\AuthorizationException;
use Illuminate\Contracts\Cache\Factory as CacheFactory;
use Illuminate\Contracts\Config\Repository as Config;
use Illuminate\Contracts\Container\Container;
use Illuminate\Contracts\Debug\ExceptionHandler;
use Illuminate\Database\Eloquent\ModelNotFoundException;
use Illuminate\Http\Request;
use Illuminate\Support\Str;
use Illuminate\Validation\ValidationException;
use JsonException;
use Cognate\Bridge\Auth\ActingAs;
use Cognate\Bridge\AuthUserResolver;
use Cognate\Bridge\BridgeException;
use Cognate\Bridge\Callback\ReentryRefused;
use Cognate\Bridge\Context\Contexts;
use Cognate\Bridge\Download;
use Cognate\Bridge\Idempotency;
use Cognate\Bridge\Peer\Scope;
use Cognate\Bridge\PublicException;
use Cognate\Bridge\Queue\Dispatcher;
use Cognate\Bridge\Responder;
use Cognate\Bridge\Schema\MethodDefinition;
use Cognate\Bridge\Schema\SchemaException;
use Cognate\Bridge\Schema\SchemaWriter;
use Cognate\Bridge\ServiceRegistry;
use Cognate\Bridge\SessionToucher;
use Cognate\Bridge\SessionWriter;
use Cognate\Bridge\Values;
use Cognate\Cognate;
use Symfony\Component\HttpFoundation\Response;
use Throwable;

/**
 * The bridge endpoints. VerifyBridgeRequest has already checked the transport and the signature
 * of every request that reaches this controller.
 *
 * - `GET  health`     protocol, versions, schema digest, max_execution_time, session cookie name
 * - `GET  schema`     the schema document
 * - `POST call`       `{"service", "method", "args"}` → `{"ok": true, "result"}`
 * - `POST auth/user`  `{"cookies", "guard"?}` → `{"ok": true, "result": {"user": ...|null}}`
 * - `POST session/touch` `{"cookies", "previous"?, "peek_flash"?}` → `{"ok": true, "result": {"id", "token", "started", "config", "xsrf", "flash_consumed", "flash_pending"}}`
 * - `POST context/resolve` `{"context", "by", "value"}` → `{"ok": true, "result": {"context": ...|null}}`
 * - `POST queue/dispatch` a call → `{"ok": true, "result": {"job", "connection", "queue", "expires_at"}}`
 *
 * A call may name the user it runs as (`"acting_as": {"guard", "id"}`, see ActingAs), carry files
 * (multipart, see callBody()) and return a Download (bytes, see Responder::download()).
 *
 * A call may name contexts (`"context": {"tenant": "acme"}`): the method runs between their
 * enter() and leave() (see Contexts).
 *
 * Every failure is answered with `{"ok": false, "error": {"code", "message", ...}}` and never
 * includes an exception message (unless the exception implements PublicException), a file path
 * or a stack trace, whatever APP_DEBUG says.
 */
final class BridgeController
{
    public function __construct(
        private readonly Container $app,
        private readonly Config $config,
        private readonly ServiceRegistry $registry,
    ) {
    }

    public function health(Request $request): Response
    {
        return $this->guarded($request, fn () => Responder::ok($request, [
            'protocol' => SchemaWriter::PROTOCOL,
            'package' => Cognate::VERSION,
            'php' => PHP_VERSION,
            'laravel' => $this->app->version(),
            'sapi' => PHP_SAPI,
            'schema_digest' => $this->registry->digest(),
            'max_execution_time' => (int) ini_get('max_execution_time'),
            'session_cookie' => (string) $this->config->get('session.cookie'),
        ]));
    }

    public function schema(Request $request): Response
    {
        return $this->guarded($request, fn () => Responder::ok($request, $this->registry->schema()));
    }

    public function call(Request $request): Response
    {
        return $this->guarded($request, function () use ($request) {
            // A call with files is multipart: the signed JSON body is its `call` part
            // (VerifyBridgeRequest checked the signature over it), and each file is a part the
            // body names with its size and SHA-256.
            $body = self::callBody($request);
            $uploads = self::isMultipart($request) ? $request->files->all() : [];
            $call = $this->parseCall($request, $body);
            $method = $call['method'];
            // A call's signed scope (docs/bridge-peers.md, "Call chains"): a deadline already
            // passed and a chain that names PHP are refused; inside the call, a package call PHP
            // makes (PeerClient) carries the chain and the deadline on.
            $scope = Scope::accept($call['input']['scope'] ?? null);
            $run = fn () => Scope::run($scope, fn () => $this->runCall($method, $call['args'], $call['context'], $call['acting_as'], $uploads));

            $key = $request->headers->get('Idempotency-Key');
            if ($key === null) {
                [$status, $payload] = $run();

                return $payload instanceof Download
                    ? Responder::download($request, $payload)
                    : Responder::json($request, $status, $payload);
            }
            if ($method->returns->kind === 'download') {
                throw new BridgeException(422, 'idempotency_unsupported', 'A call whose result is a Download can\'t carry an Idempotency-Key.');
            }
            // The fingerprint of a repeat: the call without its scope, whose deadline a retry
            // carries anew.
            $fingerprint = $scope === null ? $body : Responder::encode(array_diff_key($call['input'], ['scope' => true]));
            [$status, $payload, $replayed] = $this->idempotency(0)->run($call['service'], $call['name'], $this->idempotencyKey($key), $fingerprint, $run, self::scope($call));

            return Responder::json($request, $status, $payload, $replayed ? ['Idempotent-Replayed' => 'true'] : []);
        });
    }

    /**
     * `POST queue/dispatch`: the call goes to the PHP app's queue as a BridgeJob, signed by this
     * app, and the answer is the job's ID. The Idempotency-Key is required: a second dispatch with
     * the same key pushes nothing and answers the first job's ID.
     */
    public function dispatch(Request $request): Response
    {
        return $this->guarded($request, function () use ($request) {
            $body = (string) $request->getContent();
            $call = $this->parseCall($request, $body);
            $key = $request->headers->get('Idempotency-Key');
            if ($key === null) {
                throw BridgeException::badRequest('A queued call needs an Idempotency-Key.');
            }
            $key = $this->idempotencyKey($key);
            $options = $call['input']['job'] ?? [];
            if (! is_array($options) || ($options !== [] && array_is_list($options))) {
                throw new BridgeException(422, 'invalid_job', '`job` must be an object of queue options.');
            }

            /** @var Dispatcher $dispatcher */
            $dispatcher = $this->app->make(Dispatcher::class);
            $options = $dispatcher->options($options);
            // Fails fast on what the worker would refuse: the method, the arguments' shape, the
            // user, the contexts.
            $dispatcher->check($call['method'], $call['args'], $call['context'], $call['acting_as']);
            $run = fn () => [200, ['ok' => true, 'result' => $dispatcher->push($call['service'], $call['name'], $call['args'], $call['context'], $call['acting_as'], $key, $options)]];
            [$status, $payload, $replayed] = $this->idempotency($options['lifetime'])->run('queue:'.$call['service'], $call['name'], $key, $body, $run, self::scope($call));

            return Responder::json($request, $status, $payload, $replayed ? ['Idempotent-Replayed' => 'true'] : []);
        });
    }

    /**
     * Reads and checks what a call and a dispatch share: service, method, arguments, contexts,
     * the acting user and the schema digest.
     *
     * @return array{input: array<array-key, mixed>, service: string, name: string, method: MethodDefinition, args: array<array-key, mixed>, context: array<string, string>, acting_as: array{guard: string, id: int|string}|null}
     */
    private function parseCall(Request $request, string $body): array
    {
        return $this->parseInput($request, $this->decodeBody($body));
    }

    /**
     * `POST batch`: `{"calls": [call, ...]}`, each call as for `POST call` (service, method,
     * args, context, acting_as), run one after the other in one request. Each gets its own
     * outcome, `{"ok": true, "result"}` or `{"ok": false, "error"}`, with its `status`; one call's
     * failure doesn't stop the others, and nothing is rolled back. At most
     * `cognate-bridge.max_batch` calls (100); no files, no Download results, no Idempotency-Key.
     */
    public function batch(Request $request): Response
    {
        return $this->guarded($request, function () use ($request) {
            if ($request->headers->has('Idempotency-Key')) {
                throw new BridgeException(422, 'idempotency_unsupported', 'A batch can\'t carry an Idempotency-Key; send idempotent calls one by one with keys instead.');
            }
            $input = $this->decodeBody((string) $request->getContent());
            $calls = $input['calls'] ?? null;
            $max = max(1, (int) $this->config->get('cognate-bridge.max_batch', 100));
            if (! is_array($calls) || ! array_is_list($calls) || $calls === [] || count($calls) > $max) {
                throw BridgeException::badRequest("`calls` must be a list of 1 to {$max} calls.");
            }
            $outcomes = [];
            foreach ($calls as $call) {
                try {
                    if (! is_array($call) || ($call !== [] && array_is_list($call))) {
                        throw BridgeException::badRequest('Each call must be an object.');
                    }
                    $parsed = $this->parseInput($request, $call);
                    if ($parsed['method']->returns->kind === 'download') {
                        throw new BridgeException(422, 'not_batchable', 'A method that returns a Download can\'t be batched.');
                    }
                    [$status, $payload] = $this->runCall($parsed['method'], $parsed['args'], $parsed['context'], $parsed['acting_as']);
                } catch (BridgeException $e) {
                    [$status, $payload] = [$e->status, ['ok' => false, 'error' => $e->toArray()]];
                }
                $outcomes[] = ['status' => $status] + (is_array($payload) ? $payload : []);
            }

            return Responder::ok($request, $outcomes);
        });
    }

    /**
     * @param  array<array-key, mixed>  $input
     * @return array{input: array<array-key, mixed>, service: string, name: string, method: MethodDefinition, args: array<array-key, mixed>, context: array<string, string>, acting_as: array{guard: string, id: int|string}|null}
     */
    private function parseInput(Request $request, array $input): array
    {
        $service = $input['service'] ?? null;
        $methodName = $input['method'] ?? null;
        $args = $input['args'] ?? [];
        $context = $input['context'] ?? [];
        if (! is_array($context)) {
            throw new BridgeException(422, 'invalid_context', '`context` must be an object of context names and IDs.');
        }
        $context = Contexts::validate($context);
        if (! is_string($service) || ! is_string($methodName)) {
            throw BridgeException::badRequest('`service` and `method` must be strings.');
        }
        if (! is_array($args)) {
            throw BridgeException::invalidArguments('`args` must be an object of named arguments.');
        }
        $actingAs = $this->app->make(ActingAs::class)->parse($input['acting_as'] ?? null);

        $expected = $request->headers->get('X-Cognate-Bridge-Schema');
        if ($expected !== null && ! hash_equals($this->registry->digest(), $expected)) {
            throw new BridgeException(409, 'schema_mismatch', 'The caller was generated from another schema; regenerate the Rust client.', details: [
                'expected' => $expected,
                'actual' => $this->registry->digest(),
            ]);
        }

        $method = $this->registry->method($service, $methodName);
        if ($method === null) {
            throw BridgeException::notExposed();
        }
        if ($method->requiresUser && $actingAs === null) {
            throw BridgeException::unauthorized('unauthenticated', 'This method needs a user: send `acting_as`.');
        }

        return ['input' => $input, 'service' => $service, 'name' => $methodName, 'method' => $method, 'args' => $args, 'context' => $context, 'acting_as' => $actingAs];
    }

    /**
     * Runs a call in its contexts, as its user: `[status, payload]`, the payload being a Download
     * for a binary result. The queue worker (BridgeJob) runs its calls through it too.
     *
     * @param  array<array-key, mixed>  $args
     * @param  array<string, string>  $context
     * @param  array{guard: string, id: int|string}|null  $actingAs
     * @param  array<string, mixed>  $uploads
     * @return array{0: int, 1: array<string, mixed>|Download}
     */
    public function runCall(MethodDefinition $method, array $args, array $context, ?array $actingAs, array $uploads = []): array
    {
        $invoke = fn () => $this->app->make(ActingAs::class)->run($actingAs, fn () => $this->invoke($method, $args, $uploads));
        if ($context === []) {
            return $invoke();
        }

        return $this->app->make(Contexts::class)->run($context, $invoke);
    }

    /**
     * Idempotency keys are scoped to the call's contexts and its acting user: two tenants, or
     * two users, may use the same key.
     *
     * @param  array{context: array<string, string>, acting_as: array{guard: string, id: int|string}|null}  $call
     */
    private static function scope(array $call): string
    {
        $context = $call['context'];
        ksort($context, SORT_STRING);
        $scope = $context === [] ? '' : json_encode($context, JSON_THROW_ON_ERROR);
        if ($call['acting_as'] !== null) {
            $scope .= "\nas:".$call['acting_as']['guard'].':'.$call['acting_as']['id'];
        }

        return $scope;
    }

    private function idempotencyKey(string $key): string
    {
        if (! Idempotency::validKey($key)) {
            throw BridgeException::badRequest('Idempotency-Key must be 1 to 200 characters from A-Z, a-z, 0-9, `_`, `.`, `:` and `-`.');
        }

        return $key;
    }

    /**
     * The Idempotency-Key store, keeping outcomes for `cognate-bridge.idempotency_ttl` seconds,
     * or `$atLeast` when that is longer (a queued call's lifetime).
     */
    private function idempotency(int $atLeast): Idempotency
    {
        return new Idempotency(
            $this->app->make(CacheFactory::class)->store($this->config->get('cognate-bridge.cache_store')),
            max(1, (int) $this->config->get('cognate-bridge.idempotency_ttl', 600), $atLeast),
        );
    }

    public static function isMultipart(Request $request): bool
    {
        return str_starts_with(strtolower((string) $request->headers->get('Content-Type', '')), 'multipart/form-data');
    }

    /**
     * The signed body of a call: the raw JSON body, or a multipart call's `call` part.
     */
    public static function callBody(Request $request): string
    {
        if (! self::isMultipart($request)) {
            return (string) $request->getContent();
        }
        $part = $request->request->get('call');

        return is_string($part) ? $part : '';
    }

    public function resolveContext(Request $request): Response
    {
        return $this->guarded($request, function () use ($request) {
            $input = $this->decodeBody((string) $request->getContent());
            $name = $input['context'] ?? null;
            $by = $input['by'] ?? null;
            $value = $input['value'] ?? null;
            if (! is_string($name) || ! is_string($by) || ! is_string($value)) {
                throw BridgeException::badRequest('`context`, `by` and `value` must be strings.');
            }

            return Responder::ok($request, ['context' => $this->app->make(Contexts::class)->resolve($name, $by, $value)]);
        });
    }

    public function authUser(Request $request): Response
    {
        return $this->guarded($request, function () use ($request) {
            $input = $this->decodeBody((string) $request->getContent());
            $user = $this->app->make(AuthUserResolver::class)->resolve($input);

            return Responder::ok($request, ['user' => $user]);
        });
    }

    /**
     * `POST session/write`: writes the PHP session the browser's cookies name, under the keys
     * `cognate-bridge.session.keys` allows (SessionWriter).
     */
    public function sessionWrite(Request $request): Response
    {
        return $this->guarded($request, function () use ($request) {
            $input = $this->decodeBody((string) $request->getContent());
            $written = $this->app->make(SessionWriter::class)->write($input);

            return Responder::ok($request, $written);
        });
    }

    /**
     * `POST session/touch`: what `StartSession` does to the PHP session the browser's cookies
     * name on every `web` request, for a request the Rust app answers (SessionToucher).
     */
    public function sessionTouch(Request $request): Response
    {
        return $this->guarded($request, function () use ($request) {
            $input = $this->decodeBody((string) $request->getContent());
            $touched = $this->app->make(SessionToucher::class)->touch($input);

            return Responder::ok($request, $touched);
        });
    }

    /**
     * @param  array<array-key, mixed>  $args
     * @param  array<string, mixed>  $uploads
     * @return array{0: int, 1: array<string, mixed>|Download}
     */
    private function invoke(MethodDefinition $method, array $args, array $uploads = []): array
    {
        try {
            $named = Values::arguments($method, $args, $uploads);
            $instance = $this->app->make($method->class);
            $result = $instance->{$method->phpMethod}(...$named);
            if ($method->returns->kind === 'download') {
                if (! $result instanceof Download) {
                    throw new BridgeException(500, 'result_not_serializable', 'The exposed method\'s result is not a Download.');
                }

                return [200, $result];
            }

            return [200, ['ok' => true, 'result' => Values::encode($method->returns, $result)]];
        } catch (BridgeException $e) {
            return [$e->status, ['ok' => false, 'error' => $e->toArray()]];
        } catch (ModelNotFoundException) {
            $e = new BridgeException(404, 'model_not_found', 'A model the method looked up does not exist.');
        } catch (ValidationException $e) {
            $e = new BridgeException(422, 'validation_failed', 'The method rejected its input.', details: ['errors' => $e->errors()]);
        } catch (AuthorizationException) {
            $e = new BridgeException(403, 'forbidden', 'The method refused the action.');
        } catch (\Symfony\Component\HttpKernel\Exception\HttpExceptionInterface $e) {
            // abort(404), abort(403, '...'): the status the method chose, and its message, which
            // the app wrote for its HTTP clients.
            $status = $e->getStatusCode();
            $e = new BridgeException($status >= 400 && $status < 600 ? $status : 500, 'http_error', $e->getMessage() !== '' ? $e->getMessage() : 'The method answered with an HTTP error.', exceptionClass: self::className($e));
        } catch (ReentryRefused $e) {
            // A callback to the Rust app from inside a call it is waiting for (see RustCallback).
            $e = new BridgeException(500, 'reentry_refused', $e->getMessage(), exceptionClass: ReentryRefused::class);
        } catch (Throwable $e) {
            $traceId = (string) Str::uuid();
            $this->report($e, $traceId, $method);
            $message = $e instanceof PublicException ? $e->getMessage() : 'The PHP method threw an exception; see the PHP log for this trace_id.';
            $e = new BridgeException(500, 'application_error', $message, exceptionClass: self::className($e), traceId: $traceId);
        }

        return [$e->status, ['ok' => false, 'error' => $e->toArray()]];
    }

    /**
     * Runs an endpoint and turns anything it throws into a bridge error, so no exception reaches
     * the app's handler (which would render the message and, in debug mode, the trace).
     */
    private function guarded(Request $request, \Closure $endpoint): Response
    {
        try {
            return $endpoint();
        } catch (BridgeException $e) {
            return Responder::error($request, $e);
        } catch (SchemaException $e) {
            // Schema problems are the app's own setup errors; their messages name classes and
            // methods, never paths, so they are passed on to make deploy failures readable.
            return Responder::error($request, new BridgeException(500, 'schema_invalid', $e->getMessage()));
        } catch (Throwable $e) {
            $traceId = (string) Str::uuid();
            $this->report($e, $traceId, null);

            return Responder::error($request, new BridgeException(500, 'internal_error', 'The bridge failed; see the PHP log for this trace_id.', traceId: $traceId));
        }
    }

    /**
     * @return array<array-key, mixed>
     */
    private function decodeBody(string $body): array
    {
        if ($body === '') {
            return [];
        }
        try {
            // A session write holds a form's input, which PHP reads 512 levels deep, inside its own.
            $input = json_decode($body, true, 600, JSON_THROW_ON_ERROR | JSON_BIGINT_AS_STRING);
        } catch (JsonException) {
            throw BridgeException::badRequest('The request body is not valid JSON.');
        }
        if (! is_array($input) || ($input !== [] && array_is_list($input))) {
            throw BridgeException::badRequest('The request body must be a JSON object.');
        }

        return $input;
    }

    /**
     * The exception's class for the error response. An anonymous class's name embeds the file
     * path it was declared in, so it is reported as its parent class instead.
     */
    private static function className(Throwable $e): string
    {
        $class = new \ReflectionClass($e);
        while ($class->isAnonymous()) {
            $parent = $class->getParentClass();
            if ($parent === false) {
                return 'Throwable';
            }
            $class = $parent;
        }

        return $class->getName();
    }

    private function report(Throwable $e, string $traceId, ?MethodDefinition $method): void
    {
        try {
            $context = ['cognate_trace_id' => $traceId, 'cognate_call' => $method === null ? null : $method->service.'.'.$method->name];
            if (class_exists(\Illuminate\Log\Context\Repository::class) && $this->app->bound(\Illuminate\Log\Context\Repository::class)) {
                // Laravel 11+: the context goes into the report's log entry (and to reporters).
                $this->app->make(\Illuminate\Log\Context\Repository::class)->add($context);
                $this->app->make(ExceptionHandler::class)->report($e);

                return;
            }
            $this->app->make('log')->error('cognate bridge: '.$e::class, $context + ['exception' => $e]);
        } catch (Throwable) {
        }
    }
}
