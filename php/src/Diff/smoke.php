<?php

declare(strict_types=1);

/*
 * Runs in a cognate-diff work copy of the app, with COGNATE_DIFF_RECORD set (see
 * `cognate-diff record --smoke` and `cognate-diff smoke`): sends a request to every route that no
 * recorded request reached, as a guest and as each guard's first user (the user with the
 * smallest key), through the app's HTTP kernel, the way a feature test does. The recording
 * middleware records each one like a test's request, marked `source: smoke`.
 *
 * The method: GET when the route takes it, otherwise its first of POST, PUT, PATCH and DELETE.
 *
 * Parameters. A route with parameters gets a request when every parameter has a value from the
 * seeded copy:
 *  - a parameter bound to an Eloquent model (the action type-hints it, implicit binding) takes the
 *    route key (or the route's binding field) of the model's first row by key;
 *  - a backed enum parameter, its first case;
 *  - a parameter a resource page binds itself (Filament's resource pages: `mount($record)`,
 *    resolved through `getResource()`), the route key of its resource's model's first row;
 *  - a plain parameter the action looks up itself (`Order::find($id)`, `findOrFail`, `whereKey`,
 *    `Order::where('code', $code)`, in the action or in a method of its class it hands the
 *    parameter to; SmokeSource), that column of the model's first row;
 *  - a served disk's `{path}` (a local disk with `serve`): the upload route puts a fixed file at a
 *    fixed path through a signed upload URL, the serve route then reads that file through a signed
 *    URL; both URLs expire in 2100, so the same copy signs the same URLs. The file is removed from
 *    the copy afterwards.
 * With stancl/tenancy, a model whose table isn't in the central database is looked up inside a
 * tenant: the one another parameter of the route names (`Tenant::find($tenantId)`), else the first
 * tenant. An optional parameter without a value is left out (SmokePath). Any other parameter means
 * no smoke request for the route, listed under `errors` with the reason.
 *
 * Input. A request the validator rejects (a form request's rules or the action's own
 * `$request->validate([...])`) is sent again with input built from the rules that validator
 * applied (SmokeInput): JSON for a route in the `api` middleware group, a form otherwise, the
 * query string for GET. Both requests are recorded. Input the rules can't be satisfied with (a
 * file upload, a regex, a DNS check) is listed under `errors`.
 *
 * Writes. Every request runs inside a transaction on each database connection it opens, rolled
 * back after the response (SmokeTransactions): each one runs on the seeded database, which is
 * also what the recorder snapshots before it.
 *
 * Argument: a JSON file {"skip": ["GET uri", "POST uri", ...]}, the route keys already recorded
 * (method and route URI; HEAD counts as GET).
 * Output on stdout, as JSON: {"routes": [...], "identities": [...], "requests": [{route, as,
 * method, status, input?, error?}], "errors": [...]}.
 *
 * A fresh application serves every request, as each test gets its own. Outgoing HTTP is refused
 * (`Http::preventStrayRequests()`); mail, broadcasting and queues come from the isolated
 * environment `cognate-diff` sets.
 */

define('LARAVEL_START', microtime(true));

$root = getcwd();
require $root.'/vendor/autoload.php';

$plan = json_decode((string) file_get_contents($argv[1] ?? ''), true);
$skip = [];
foreach ((array) ($plan['skip'] ?? []) as $key) {
    $skip[(string) $key] = true;
}

// A fresh application per request, as each test gets its own. Applications are never flushed:
// the error and exception handlers a booted application installed stay valid, and the next
// bootstrap installs its own on top. (`HandleExceptions::flushState()` reaches into PHPUnit's
// configuration in Laravel 12+, which doesn't exist outside a test run.)
$boot = static function () use ($root): array {
    $app = require $root.'/bootstrap/app.php';
    // As Laravel's tests boot it (CreatesApplication): the console kernel's bootstrappers, which
    // bind a request for the app's URL (SetRequestForConsole) that guards and the URL generator
    // need before the first request arrives; the HTTP kernel then handles each request.
    $app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
    $kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);
    if (class_exists(Illuminate\Support\Facades\Http::class) && method_exists(Illuminate\Http\Client\Factory::class, 'preventStrayRequests')) {
        Illuminate\Support\Facades\Http::preventStrayRequests();
    }

    return [$app, $kernel];
};

$errors = [];
[$app] = $boot();
$failure = static fn (Throwable $e): string => $e::class.': '.mb_strimwidth((string) strtok($e->getMessage(), "\n"), 0, 300, '...');

// stancl/tenancy: its tenant model, and a lookup run inside a tenant (initialized, then ended).
$tenantClass = null;
if (function_exists('tenancy') && class_exists(Stancl\Tenancy\Tenancy::class)) {
    $configured = config('tenancy.tenant_model');
    if (is_string($configured) && class_exists($configured) && is_subclass_of($configured, Illuminate\Database\Eloquent\Model::class)) {
        $tenantClass = $configured;
    }
}
$isTenantModel = static fn (string $class): bool => $tenantClass !== null && ($class === $tenantClass || is_subclass_of($class, $tenantClass));
$firstTenant = static function () use ($tenantClass): ?Illuminate\Database\Eloquent\Model {
    static $tenant = false;
    if ($tenant === false) {
        try {
            $model = new $tenantClass();
            $tenant = $tenantClass::query()->orderBy($model->getKeyName())->first();
        } catch (Throwable) {
            $tenant = null;
        }
    }

    return $tenant;
};
$inTenant = static function (Illuminate\Database\Eloquent\Model $tenant, callable $run): mixed {
    tenancy()->initialize($tenant);
    try {
        return $run();
    } finally {
        tenancy()->end();
    }
};

/*
 * The first row by key of a model's query: [value of $field, problem, the row]. The query is
 * built by $query (inside a tenant when the central database has no such table and there is a
 * tenant to look in: $tenant, else the first one).
 */
$firstRow = static function (string $name, string $class, callable $query, Illuminate\Database\Eloquent\Model $model, string $field, ?Illuminate\Database\Eloquent\Model $tenant = null) use ($failure, $tenantClass, $isTenantModel, $firstTenant, $inTenant): array {
    $fetch = static fn (): ?Illuminate\Database\Eloquent\Model => $query()->reorder()->orderBy($model->getQualifiedKeyName())->first();
    $where = '';
    try {
        $row = $fetch();
    } catch (Illuminate\Database\QueryException $e) {
        $tenant ??= $tenantClass !== null && ! $isTenantModel($class) ? $firstTenant() : null;
        if ($tenant === null) {
            return [null, '{'.$name.'} ('.$class.'): '.$failure($e), null];
        }
        try {
            $row = $inTenant($tenant, $fetch);
            $where = ' of tenant '.$tenant->getKey();
        } catch (Throwable $e2) {
            return [null, '{'.$name.'} ('.$class.'), also in tenant '.$tenant->getKey().': '.$failure($e2), null];
        }
    } catch (Throwable $e) {
        return [null, '{'.$name.'} ('.$class.'): '.$failure($e), null];
    }
    if ($row === null) {
        return [null, '{'.$name.'}: no '.$class.' row in the seeded database'.$where, null];
    }
    $value = $row->getAttribute($field);

    return is_scalar($value) ? [(string) $value, null, $row] : [null, '{'.$name.'}: '.$class.'::'.$field.' of the first row is not a scalar', null];
};

// The action as a reflected function: a controller method (`Class@method`, an invokable class's
// `__invoke`) or a closure.
$actionOf = static function (Illuminate\Routing\Route $route): ?ReflectionFunctionAbstract {
    $uses = $route->getAction('uses');
    try {
        if ($uses instanceof Closure) {
            return new ReflectionFunction($uses);
        }
        if (is_string($uses)) {
            [$class, $method] = str_contains($uses, '@') ? explode('@', $uses, 2) : [$uses, '__invoke'];
            if (class_exists($class) && method_exists($class, $method)) {
                return new ReflectionMethod($class, $method);
            }
        }
    } catch (Throwable) {
    }

    return null;
};

/*
 * The values of a route's parameters in the seeded database (see the top of this file). Returns
 * [values, problems]: problems are keyed by parameter name (or `*` for the whole route), each the
 * reason the parameter has no value.
 */
$parameterValues = static function ($app, Illuminate\Routing\Route $route) use ($failure, $firstRow, $actionOf, $isTenantModel): array {
    $values = [];
    $problems = [];
    $names = $route->parameterNames();
    $named = static function (string $name) use ($names): ?string {
        foreach ([$name, Illuminate\Support\Str::snake($name)] as $candidate) {
            if (in_array($candidate, $names, true)) {
                return $candidate;
            }
        }

        return null;
    };
    try {
        $models = $route->signatureParameters(['subClass' => Illuminate\Contracts\Routing\UrlRoutable::class]);
        $enums = $route->signatureParameters(['backedEnum' => true]);
    } catch (Throwable $e) {
        return [[], ['*' => $failure($e)]];
    }
    foreach ($models as $parameter) {
        $name = $named($parameter->getName());
        $class = Illuminate\Support\Reflector::getParameterClassName($parameter);
        if ($name === null || ! is_string($class) || ! is_subclass_of($class, Illuminate\Database\Eloquent\Model::class)) {
            continue;
        }
        try {
            $model = $app->make($class);
        } catch (Throwable $e) {
            $problems[$name] = '{'.$name.'} ('.$class.'): '.$failure($e);

            continue;
        }
        [$value, $problem] = $firstRow($name, $class, static fn () => $class::query(), $model, $route->bindingFieldFor($name) ?? $model->getRouteKeyName());
        if ($value !== null) {
            $values[$name] = $value;
        } else {
            $problems[$name] = $problem;
        }
    }
    // A page that binds a parameter itself, through its resource: Filament's resource pages take
    // `mount(int|string $record)` and resolve it with `getResource()::resolveRecordRouteBinding()`,
    // that is the resource's model (`getModel()`), by the resource's record route key
    // (`getRecordRouteKeyName()`, else the model's route key), through its route-binding query.
    // Recognised by shape, not by class: the action class has a public static getResource() that
    // names a class with a public static getModel() returning an Eloquent model, and a mount()
    // parameter of the route parameter's name.
    $publicStatic = static function (string $class, string $method): bool {
        if (! method_exists($class, $method)) {
            return false;
        }
        $reflection = new ReflectionMethod($class, $method);

        return $reflection->isPublic() && $reflection->isStatic();
    };
    $uses = $route->getAction('uses');
    $page = is_string($uses) ? Illuminate\Support\Str::before($uses, '@') : null;
    if (is_string($page) && class_exists($page) && method_exists($page, 'mount') && $publicStatic($page, 'getResource')) {
        foreach ((new ReflectionMethod($page, 'mount'))->getParameters() as $parameter) {
            $name = $named($parameter->getName());
            if ($name === null || isset($values[$name]) || isset($problems[$name])) {
                continue;
            }
            try {
                $resource = $page::getResource();
                $class = is_string($resource) && class_exists($resource) && $publicStatic($resource, 'getModel') ? $resource::getModel() : null;
                if (! is_string($class) || ! is_subclass_of($class, Illuminate\Database\Eloquent\Model::class)) {
                    continue;
                }
                $model = $app->make($class);
                $field = ($publicStatic($resource, 'getRecordRouteKeyName') ? $resource::getRecordRouteKeyName() : null) ?? $model->getRouteKeyName();
            } catch (Throwable $e) {
                $problems[$name] = '{'.$name.'} (resource page '.$page.'): '.$failure($e);

                continue;
            }
            // Outside a request the resource's route-binding query may need what only a request
            // has (a panel, a user): then the model's own query.
            $query = static function () use ($resource, $class, $publicStatic): Illuminate\Database\Eloquent\Builder {
                if ($publicStatic($resource, 'getRecordRouteBindingEloquentQuery')) {
                    try {
                        $query = $resource::getRecordRouteBindingEloquentQuery();
                        if ($query instanceof Illuminate\Database\Eloquent\Builder) {
                            return $query;
                        }
                    } catch (Throwable) {
                    }
                }

                return $class::query();
            };
            [$value, $problem] = $firstRow($name, $class, $query, $model, (string) $field);
            if ($value === null) {
                // A route-binding query that scopes rows to the logged-in user (`visibleTo(auth()
                // ->user())`) finds none outside a request: then the model's own first row.
                [$value] = $firstRow($name, $class, static fn () => $class::query(), $model, (string) $field);
                $problem = $value === null ? $problem : null;
            }
            if ($value !== null) {
                $values[$name] = $value;
            } else {
                $problems[$name] = $problem;
            }
        }
    }
    foreach ($enums as $parameter) {
        $name = $named($parameter->getName());
        $class = Illuminate\Support\Reflector::getParameterClassName($parameter);
        if ($name === null || ! is_string($class) || ! enum_exists($class)) {
            continue;
        }
        $cases = $class::cases();
        if ($cases !== []) {
            $values[$name] = (string) $cases[0]->value;
        }
    }

    // Plain parameters the action looks up itself. Laravel passes the route's parameters to the
    // action by position, after the dependencies the container resolves (a class that isn't a
    // model or an enum), so the n-th remaining parameter of the action takes the n-th route
    // parameter. A tenant parameter is looked up first: the others are then looked up inside it.
    $function = $actionOf($route);
    $plain = array_values(array_filter($names, static fn (string $n): bool => ! isset($values[$n]) && ! isset($problems[$n])));
    if ($function !== null && $plain !== []) {
        $receivers = [];
        foreach ($function->getParameters() as $parameter) {
            $class = Illuminate\Support\Reflector::getParameterClassName($parameter);
            if (is_string($class) && ! is_subclass_of($class, Illuminate\Database\Eloquent\Model::class) && ! enum_exists($class)) {
                continue;
            }
            $receivers[] = $parameter->getName();
        }
        $byRoute = [];
        foreach ($names as $i => $routeName) {
            if (isset($receivers[$i])) {
                $byRoute[$routeName] = $receivers[$i];
            }
        }
        $lookups = [];
        foreach ($plain as $name) {
            if (isset($byRoute[$name])) {
                $lookups[$name] = array_values(array_filter(
                    Cognate\Diff\SmokeSource::lookups($function, $byRoute[$name]),
                    static fn (array $l): bool => class_exists($l['class']) && is_subclass_of($l['class'], Illuminate\Database\Eloquent\Model::class),
                ));
            }
        }
        $isTenantLookup = static fn (array $found): bool => ($found[0] ?? null) !== null && $isTenantModel($found[0]['class']);
        uksort($lookups, static fn (string $a, string $b): int => ($isTenantLookup($lookups[$a]) ? 0 : 1) <=> ($isTenantLookup($lookups[$b]) ? 0 : 1)
            ?: array_search($a, $names, true) <=> array_search($b, $names, true));
        $tenant = null;
        foreach ($lookups as $name => $found) {
            if ($found === []) {
                continue;
            }
            $reasons = [];
            foreach ($found as $lookup) {
                $class = $lookup['class'];
                try {
                    $model = $app->make($class);
                } catch (Throwable $e) {
                    $reasons[] = $class.': '.$failure($e);

                    continue;
                }
                [$value, $problem, $row] = $firstRow($name, $class, static fn () => $class::query(), $model, $lookup['column'] ?? $model->getKeyName(), $isTenantModel($class) ? null : $tenant);
                if ($value !== null) {
                    $values[$name] = $value;
                    if ($isTenantModel($class)) {
                        $tenant = $row;
                    }

                    break;
                }
                $reasons[] = $problem.' (looked up at '.$lookup['at'].')';
            }
            if (! isset($values[$name])) {
                $problems[$name] = implode('; ', $reasons);
            }
        }
    }

    return [$values, $problems];
};

/*
 * A served disk's routes (Laravel's `serve` option on a local disk): `storage.<disk>` reads a file
 * through a signed URL, `storage.<disk>.upload` writes one through a signed upload URL. Returns
 * [disk, upload?] for such a route, null otherwise.
 */
$servedDisk = static function (Illuminate\Routing\Route $route): ?array {
    $name = (string) $route->getName();
    if (preg_match('/^storage\.(.+?)(\.upload)?$/', $name, $m) !== 1 || ! in_array('path', $route->parameterNames(), true)) {
        return null;
    }
    $disk = (array) config('filesystems.disks.'.$m[1], []);
    if (($disk['driver'] ?? null) !== 'local' || ! ($disk['serve'] ?? false)) {
        return null;
    }

    return [$m[1], ($m[2] ?? '') === '.upload'];
};
// The file a served disk's smoke requests write and read, and its content.
$smokeFile = 'cognate-smoke/smoke.txt';
$smokeContent = "cognate-diff smoke file\n";
$expires = new DateTimeImmutable('2100-01-01 00:00:00 UTC');
$relative = static function (string $url): string {
    $parts = parse_url($url);

    return ($parts['path'] ?? '/').(isset($parts['query']) ? '?'.$parts['query'] : '');
};

$targets = [];
$diskFiles = [];
foreach ($app->make('router')->getRoutes()->getRoutes() as $route) {
    $methods = array_map('strtoupper', $route->methods());
    $method = in_array('GET', $methods, true) ? 'GET' : (array_values(array_intersect(['POST', 'PUT', 'PATCH', 'DELETE'], $methods))[0] ?? null);
    if ($method === null) {
        continue;
    }
    $uri = $route->uri();
    $domain = $route->getDomain();
    if (is_string($domain) && str_contains($domain, '{')) {
        continue;
    }
    $trimmed = trim($uri, '/');
    $uriKey = $trimmed === '' ? '/' : $trimmed;
    $key = $method.' '.$uriKey;
    $reached = false;
    foreach ($methods as $m) {
        if (isset($skip[($m === 'HEAD' ? 'GET' : $m).' '.$uriKey])) {
            $reached = true;
        }
    }
    if ($reached) {
        continue;
    }
    $json = in_array('api', (array) $route->gatherMiddleware(), true);
    $path = '/'.$trimmed;
    $body = null;
    $order = $key;
    $disk = $servedDisk($route);
    if ($disk !== null) {
        [$diskName, $upload] = $disk;
        try {
            $storage = Illuminate\Support\Facades\Storage::disk($diskName);
            $diskFiles[$diskName] ??= $storage->exists($smokeFile);
            if ($upload) {
                $path = $relative($storage->temporaryUploadUrl($smokeFile, $expires)['url']);
                $body = ['type' => 'text/plain', 'content' => $smokeContent];
            } else {
                $path = $relative($storage->temporaryUrl($smokeFile, $expires));
            }
        } catch (Throwable $e) {
            $errors[] = 'route '.$key.': no smoke request: the disk '.$diskName.' signs no URL: '.$failure($e);

            continue;
        }
        // The upload first, then the read of the file it wrote.
        $order = 'storage.'.$diskName.($upload ? '#0' : '#1');
    } elseif (str_contains($uri, '{')) {
        [$values, $problems] = $parameterValues($app, $route);
        [$filled, $reason] = isset($problems['*'])
            ? [null, $problems['*']]
            : Cognate\Diff\SmokePath::build($uri, $values, array_filter((array) $route->wheres, 'is_string'), $problems);
        if ($filled === null) {
            $other = array_values(array_diff($problems, [$reason]));
            $errors[] = 'route '.$key.': no smoke request: '.$reason.($other !== [] ? ' ('.implode('; ', $other).')' : '');

            continue;
        }
        $path = $filled;
    }
    $targets[$order] = ['key' => $key, 'method' => $method, 'path' => $path, 'domain' => is_string($domain) && $domain !== '' ? $domain : null, 'json' => $json, 'body' => $body];
}
ksort($targets, SORT_STRING);

$identities = [['guard' => null, 'id' => null, 'class' => null]];
$guards = (array) config('auth.guards', []);
ksort($guards);
foreach ($guards as $name => $guard) {
    $provider = (array) config('auth.providers.'.(string) (($guard['provider'] ?? '') ?: ''), []);
    $class = $provider['model'] ?? null;
    if (($provider['driver'] ?? null) !== 'eloquent' || ! is_string($class) || ! class_exists($class)) {
        $errors[] = 'guard '.$name.': not an Eloquent user provider, no user';

        continue;
    }
    try {
        $model = $app->make($class);
        $user = $class::query()->orderBy($model->getKeyName())->first();
    } catch (Throwable $e) {
        $errors[] = 'guard '.$name.': '.$e::class.': '.$e->getMessage();

        continue;
    }
    if ($user === null) {
        $errors[] = 'guard '.$name.': no user in the database';

        continue;
    }
    $identities[] = ['guard' => (string) $name, 'id' => $user->getKey(), 'class' => $class];
}

/*
 * What an `exists`/`unique` rule looks up: the first value of a column (`exists`) or whether a
 * value is taken (`unique`). The table may be `connection.table` or a model class, as Laravel's
 * rules allow; a table missing from the central database is looked up in the first tenant.
 */
$lookup = static function (string $kind, string $table, string $column, ?string $value) use ($tenantClass, $firstTenant, $inTenant): mixed {
    $connection = null;
    if (class_exists($table) && is_subclass_of($table, Illuminate\Database\Eloquent\Model::class)) {
        $model = new $table();
        $connection = $model->getConnectionName();
        $table = $model->getTable();
    } elseif (str_contains($table, '.') && array_key_exists(explode('.', $table, 2)[0], (array) config('database.connections', []))) {
        [$connection, $table] = explode('.', $table, 2);
    }
    $run = static function () use ($kind, $table, $column, $value, $connection): mixed {
        $query = Illuminate\Support\Facades\DB::connection($connection)->table($table);

        return $kind === 'exists'
            ? $query->whereNotNull($column)->orderBy($column)->value($column)
            : $query->where($column, $value)->exists();
    };
    try {
        return $run();
    } catch (Illuminate\Database\QueryException $e) {
        $tenant = $tenantClass !== null ? $firstTenant() : null;
        if ($tenant === null) {
            throw $e;
        }

        return $inTenant($tenant, $run);
    }
};

/*
 * The rules the validator applied, as SmokeInput reads them: field => [[Name, params], ...].
 * Rule objects become their string form (`in`, `exists`, `unique`, conditional rules), an `Enum`
 * its allowed cases, a `Password` and a `File` their names; anything else is `Custom`.
 */
$rulesOf = static function (object $validator): array {
    $rules = [];
    $read = static function ($rule): array {
        if (is_string($rule)) {
            return [Cognate\Diff\SmokeInput::parse($rule)];
        }
        if ($rule instanceof Illuminate\Validation\Rules\Enum) {
            $get = static fn (string $property): mixed => (fn () => $this->{$property} ?? null)->call($rule);
            $type = $get('type');
            $only = (array) ($get('only') ?? []);
            $except = (array) ($get('except') ?? []);
            $cases = [];
            $int = false;
            if (is_string($type) && enum_exists($type) && method_exists($type, 'cases')) {
                foreach ($type::cases() as $case) {
                    if (($only !== [] && ! in_array($case, $only, true)) || in_array($case, $except, true) || ! property_exists($case, 'value')) {
                        continue;
                    }
                    $int = is_int($case->value);
                    $cases[] = (string) $case->value;
                }
            }

            return $int ? [['Enum', $cases], ['EnumInt', []]] : [['Enum', $cases]];
        }
        if ($rule instanceof Illuminate\Validation\Rules\Password) {
            return [['Password', []]];
        }
        if (class_exists(Illuminate\Validation\Rules\File::class) && $rule instanceof Illuminate\Validation\Rules\File) {
            return [['File', []]];
        }
        if (is_object($rule) && ! $rule instanceof Closure && method_exists($rule, '__toString')) {
            $text = (string) $rule;

            return $text === '' ? [] : array_map(static fn (string $r): array => Cognate\Diff\SmokeInput::parse($r), explode('|', $text));
        }

        return [['Custom', [is_object($rule) ? $rule::class : gettype($rule)]]];
    };
    $add = static function (string $field, mixed $list) use (&$rules, $read): void {
        if (is_string($list)) {
            $list = str_contains($list, 'regex:') ? [$list] : explode('|', $list);
        }
        foreach ((array) $list as $rule) {
            foreach ($read($rule) as $parsed) {
                $rules[$field][] = $parsed;
            }
        }
    };
    // The rules as given too, so a wildcard field (`items.*.name`) is there without data.
    $initial = (fn () => $this->initialRules ?? null)->call($validator);
    foreach (method_exists($validator, 'getRules') ? (array) $validator->getRules() : [] as $field => $list) {
        $add((string) $field, $list);
    }
    foreach (is_array($initial) ? $initial : [] as $field => $list) {
        if (str_contains((string) $field, '*') && ! isset($rules[(string) $field])) {
            $add((string) $field, $list);
        }
    }

    return $rules;
};

$host = parse_url((string) config('app.url', 'http://localhost'), PHP_URL_HOST) ?: 'localhost';

// One smoke request, recorded by the app's recording middleware and rolled back. Returns [row,
// the exception the response carries].
$send = static function (array $target, array $who, ?array $input) use ($boot, $host): array {
    $as = $who['guard'] === null ? 'guest' : $who['guard'].':'.$who['id'];
    $method = $target['method'];
    Cognate\Diff\TestContext::start('smoke: '.$method.' '.strtok($target['path'], '?').' as '.$as.($input !== null ? ' (input from the validation rules)' : ''), null);
    Cognate\Diff\TestContext::$source = 'smoke';
    $row = ['route' => $target['key'], 'as' => $as, 'method' => $method, 'status' => null];
    if ($input !== null) {
        $row['input'] = true;
    }
    $exception = null;
    $tx = null;
    try {
        [$app, $kernel] = $boot();
        $tx = Cognate\Diff\SmokeTransactions::begin($app);
        if ($who['guard'] !== null) {
            $user = $who['class']::query()->find($who['id']);
            $app['auth']->guard($who['guard'])->setUser($user);
            $app['auth']->shouldUse($who['guard']);
        }
        $server = [
            'HTTP_HOST' => $target['domain'] ?? $host,
            'HTTP_ACCEPT' => $target['json'] ? 'application/json' : 'text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8',
        ];
        $parameters = [];
        $content = null;
        if ($target['body'] !== null) {
            $server['CONTENT_TYPE'] = $target['body']['type'];
            $content = $target['body']['content'];
        } elseif ($input !== null) {
            if ($method === 'GET' || ! $target['json']) {
                $parameters = $input;
            } else {
                $server['CONTENT_TYPE'] = 'application/json';
                $content = json_encode($input, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR);
            }
        }
        $request = Illuminate\Http\Request::create($target['path'], $method, $parameters, [], [], $server, $content);
        $response = $kernel->handle($request);
        $row['status'] = $response->getStatusCode();
        $exception = property_exists($response, 'exception') ? $response->exception : null;
        $kernel->terminate($request, $response);
    } catch (Throwable $e) {
        $row['error'] = $e::class.': '.$e->getMessage();
    } finally {
        if ($tx !== null) {
            $tx->rollBack();
            if ($tx->problems !== []) {
                $row['rollback'] = $tx->problems;
            }
        }
        Cognate\Diff\TestContext::$source = null;
    }

    return [$row, $exception];
};

$done = [];
foreach ($targets as $target) {
    foreach ($identities as $who) {
        [$row, $exception] = $send($target, $who, null);
        $done[] = $row;
        if (! $exception instanceof Illuminate\Validation\ValidationException || $target['body'] !== null) {
            continue;
        }
        // The validator rejected the request: again, with input its rules accept.
        try {
            $rules = $rulesOf($exception->validator);
            [$input, $problems, $notes] = Cognate\Diff\SmokeInput::build($rules, $lookup, $target['json'] && $target['method'] !== 'GET');
        } catch (Throwable $e) {
            [$input, $problems, $notes] = [null, [$failure($e)], []];
        }
        if ($input === null) {
            $errors[] = 'route '.$target['key'].' as '.$row['as'].': no input its validation rules accept: '.implode('; ', $problems);

            continue;
        }
        [$again, $exception] = $send($target, $who, $input);
        if ($notes !== []) {
            $again['notes'] = $notes;
        }
        if ($exception instanceof Illuminate\Validation\ValidationException) {
            $errors[] = 'route '.$target['key'].' as '.$row['as'].': the input built from the rules was rejected too: '.implode(', ', array_keys($exception->errors()));
        }
        $done[] = $again;
    }
}

// The file the served disks' smoke requests wrote, removed from the copy (only where smoke.php
// wrote it: a file that was there before stays).
foreach ($diskFiles as $diskName => $existed) {
    if ($existed) {
        continue;
    }
    try {
        $storage = Illuminate\Support\Facades\Storage::disk($diskName);
        $storage->delete($smokeFile);
        $directory = dirname($smokeFile);
        if ($storage->allFiles($directory) === [] && $storage->allDirectories($directory) === []) {
            $storage->deleteDirectory($directory);
        }
    } catch (Throwable $e) {
        $errors[] = 'disk '.$diskName.': the smoke file was not removed: '.$failure($e);
    }
}

$names = [];
foreach ($identities as $who) {
    $names[] = $who['guard'] === null ? 'guest' : $who['guard'].':'.$who['id'];
}
$routes = [];
foreach ($targets as $target) {
    $routes[] = $target['key'];
}
echo json_encode([
    'routes' => $routes,
    'identities' => $names,
    'requests' => $done,
    'errors' => $errors,
], JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_INVALID_UTF8_SUBSTITUTE);
