<?php

declare(strict_types=1);

/*
 * Runs in the app's directory (the work copy): boots the app the way `artisan` does and prints,
 * as JSON, every route the router holds, in the order the router tries them, with its `where()`
 * constraints. `route:list --json` sorts the routes by URI and doesn't print the constraints;
 * the generator needs both (a constraint decides which route answers, and the first match wins).
 *
 * Output: [{order, domain, methods[], uri, listed_uri, wheres{param: regex}, fallback,
 * excluded_middleware[], scheme, session_lock, defaults[[key, value]], middleware_expanded[], explicit_bindings[],
 * bindings[]}]. `listed_uri` is the URI as `route:list` prints it, with any `{x:col}` binding field
 * (cognate_listed_uri): the caller matches each route:list entry to its route by it, or by `uri`
 * on Laravel versions that print the URI without the fields. `order` is the position PHP tries the
 * route at: registration order, with fallback routes last (the RouteCollection matches them
 * after every other route).
 * `excluded_middleware` is what the route leaves out (`->withoutMiddleware(..)`), which
 * `route:list` doesn't print either: the generator needs it for the CSRF middleware.
 * `scheme` is `http` or `https` when the route's action restricts it to one (Laravel's
 * SchemeValidator), null otherwise. `session_lock` is true, and written only then, where the route
 * takes the session's lock (`->block()`, or `session.block` for every route). `middleware_expanded` is the route's middleware with every
 * group and alias resolved, as the router runs it (RouteMiddleware): a throttle inside a group
 * (`throttleApi()`) is visible there, and not in route:list's names. A route whose middleware
 * can't be resolved has no `middleware_expanded`; when the HTTP kernel can't be built, no route
 * has it, and the reason goes to stderr after RouteMiddleware::WARNING. `defaults` are the
 * route's `defaults()` as pairs, in the order the route set them: the router passes them to the
 * action after the parameters the path matched (RouteParameterBinder::replaceDefaults), and
 * PHP passes the parameters by position. A value that isn't a scalar or null is written as
 * {"type": ..}.
 * `explicit_bindings` are the route's parameters with a router binder (`Route::bind`,
 * `Route::model`), always written ([] = none). `bindings` are the handler parameters implicit route
 * model binding resolves (cognate_route_bindings), [] = none; a route has no `bindings` when its
 * handler's signature can't be read.
 */

define('LARAVEL_START', microtime(true));

$root = getcwd();
require $root.'/vendor/autoload.php';
if (! class_exists(Cognate\Audit\Facts\RouteMiddleware::class, false)) {
    require __DIR__.'/RouteMiddleware.php';
}

$app = require $root.'/bootstrap/app.php';

// The groups and aliases reach the router when the HTTP kernel is built (RouteMiddleware). Before
// the providers boot, as in a web request: built after them, it would take out what they added.
$unavailable = Cognate\Audit\Facts\RouteMiddleware::kernel(static fn () => $app->make(Illuminate\Contracts\Http\Kernel::class));
if ($unavailable !== null) {
    fwrite(STDERR, Cognate\Audit\Facts\RouteMiddleware::WARNING.$unavailable."\n");
}
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

$router = $app->make('router');
$routes = [];
$fallbacks = [];
foreach ($router->getRoutes()->getRoutes() as $route) {
    if ($route->isFallback) {
        $fallbacks[] = $route;
    } else {
        $routes[] = $route;
    }
}

require_once __DIR__.'/ForwardReads.php';
$forwardReads = new Cognate\Audit\Facts\ForwardReads;
$out = [];
$order = 0;
foreach ([...$routes, ...$fallbacks] as $route) {
    $wheres = [];
    foreach ($route->wheres as $parameter => $pattern) {
        if (is_string($parameter) && is_string($pattern)) {
            $wheres[$parameter] = $pattern;
        }
    }
    ksort($wheres);
    $entry = [
        'order' => $order,
        'domain' => $route->getDomain(),
        'methods' => $route->methods(),
        'uri' => $route->uri(),
        'listed_uri' => cognate_listed_uri($route),
        'wheres' => (object) $wheres,
        'fallback' => (bool) $route->isFallback,
        'excluded_middleware' => array_values(array_filter($route->excludedMiddleware(), 'is_string')),
        'scheme' => $route->httpOnly() ? 'http' : ($route->secure() ? 'https' : null),
        'defaults' => array_map(
            static fn (int|string $key, mixed $value): array => [(string) $key, is_scalar($value) || $value === null ? $value : ['type' => get_debug_type($value)]],
            array_keys($route->defaults),
            array_values($route->defaults),
        ),
    ];
    if ($route->locksFor() || $app->make('config')->get('session.block', false)) {
        $entry['session_lock'] = true;
    }
    $expanded = $unavailable === null ? Cognate\Audit\Facts\RouteMiddleware::expand($router, $route) : null;
    if ($expanded !== null) {
        $entry['middleware_expanded'] = $expanded;
    }
    $entry['explicit_bindings'] = cognate_explicit_bindings($router, $route);
    $bindings = cognate_route_bindings($app, $route, $entry['explicit_bindings']);
    if ($bindings !== null) {
        $entry['bindings'] = $bindings;
    }
    $reads = $forwardReads->action($route->getAction('uses'), $expanded ?? []);
    if ($reads !== []) {
        $entry['forward_reads'] = $reads;
    }
    $out[] = $entry;
    $order++;
}

echo json_encode($out, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR);

/**
 * The route's URI with its `{x:col}` binding fields, which the router keeps out of uri() and in
 * bindingFields(). Each field goes back into its required `{x}` parameter, never into an optional
 * `{x?}` one; a parameter without a field stays as uri() has it.
 */
function cognate_listed_uri(Illuminate\Routing\Route $route): string
{
    $fields = $route->bindingFields();
    // Matches newer route:list, which prints the field in a required parameter only.
    $listed = preg_replace_callback(
        '/\{(\w+)\}/',
        static fn (array $m): string => is_string($fields[$m[1]] ?? null) && $fields[$m[1]] !== '' ? '{'.$m[1].':'.$fields[$m[1]].'}' : $m[0],
        $route->uri(),
    );

    return is_string($listed) ? $listed : $route->uri();
}

/**
 * The route's parameters that have a router binder (`Route::bind`, `Route::model`): the router
 * resolves them before implicit binding runs (Router::substituteBindings), so implicit binding
 * skips them and a handler's plain parameter gets the binder's value.
 *
 * @return list<string>
 */
function cognate_explicit_bindings(Illuminate\Routing\Router $router, Illuminate\Routing\Route $route): array
{
    $out = [];
    foreach ($route->parameterNames() as $name) {
        if ($router->getBindingCallback($name) !== null) {
            $out[] = $name;
        }
    }

    return $out;
}

/**
 * The handler parameters implicit route model binding resolves, as
 * ImplicitRouteBinding::resolveForRoute picks them: a parameter whose type is a UrlRoutable,
 * named like a route parameter (as is, or snake_cased), and not already bound by a router binder.
 * For each: the column PHP queries (the route's `{x:col}` field, else the model's
 * getRouteKeyName()), which class declares getRouteKeyName and any of the resolver methods, and
 * whether the binding is scoped to a parent model. Null when the handler's signature can't be
 * read: the generator then knows nothing about this route's bindings.
 *
 * @param  list<string>  $explicit
 * @return list<array<string, mixed>>|null
 */
function cognate_route_bindings(Illuminate\Foundation\Application $app, Illuminate\Routing\Route $route, array $explicit): ?array
{
    try {
        $signature = $route->signatureParameters(['subClass' => Illuminate\Contracts\Routing\UrlRoutable::class]);
    } catch (Throwable) {
        return null;
    }
    $names = $route->parameterNames();
    $matched = [];
    foreach ($signature as $parameter) {
        $variable = $parameter->getName();
        $name = in_array($variable, $names, true) ? $variable : null;
        if ($name === null && in_array(Illuminate\Support\Str::snake($variable), $names, true)) {
            $name = Illuminate\Support\Str::snake($variable);
        }
        if ($name !== null && ! in_array($name, $explicit, true)) {
            $matched[] = [$parameter, $name];
        }
    }
    // What may hold a model at run time: a parameter with a router binder (its return type can't
    // be known) or one implicit binding resolves. Counting all of them, whatever the order the
    // handler declares them in, can only make more bindings scoped, which fails closed.
    $bound = array_merge($explicit, array_map(static fn (array $m): string => $m[1], $matched));
    $out = [];
    foreach ($matched as [$parameter, $name]) {
        $variable = $parameter->getName();
        $class = Illuminate\Support\Reflector::getParameterClassName($parameter);
        $entry = ['parameter' => $name, 'variable' => $variable, 'class' => $class];
        $field = $route->bindingFieldFor($name);
        $entry['field_from'] = $field !== null ? 'route' : 'model';
        try {
            $instance = $app->make($class);
            $entry['eloquent'] = $instance instanceof Illuminate\Database\Eloquent\Model;
            $entry['field'] = $field ?? $instance->getRouteKeyName();
            $key = new ReflectionMethod($instance, 'getRouteKeyName');
            $entry['route_key_by'] = $key->getDeclaringClass()->getName();
            // Where the override is written (the model, a parent class or a trait), relative to the
            // app: the generator reads the method there.
            if ($entry['route_key_by'] !== Illuminate\Database\Eloquent\Model::class && is_string($key->getFileName())) {
                $file = $key->getFileName();
                $base = rtrim($app->basePath(), '/').'/';
                $entry['route_key_at'] = (str_starts_with($file, $base) ? substr($file, strlen($base)) : $file).':'.$key->getStartLine();
            }
            $resolvers = [];
            foreach (['resolveRouteBinding', 'resolveChildRouteBinding', 'resolveSoftDeletableRouteBinding', 'resolveSoftDeletableChildRouteBinding', 'resolveRouteBindingQuery', 'childRouteBindingRelationshipName'] as $method) {
                if (method_exists($instance, $method)) {
                    $by = (new ReflectionMethod($instance, $method))->getDeclaringClass()->getName();
                    if ($by !== Illuminate\Database\Eloquent\Model::class) {
                        $resolvers[$method] = $by;
                    }
                }
            }
            $entry['resolver_by'] = (object) $resolvers;
        } catch (Throwable $e) {
            $entry['error'] = get_class($e);
        }
        // ImplicitRouteBinding scopes a binding to the route parameter right before it
        // (Route::parentOfParameter) when that one holds a model, unless the route prevents
        // scoping, and when the route enforces scoping or names a field for this one.
        $position = array_search($name, $names, true);
        $parent = is_int($position) && $position > 0 ? $names[$position - 1] : null;
        $entry['scoped'] = $parent !== null
            && in_array($parent, $bound, true)
            && ! $route->preventsScopedBindings()
            && ($route->enforcesScopedBindings() || $field !== null);
        $entry['trashed'] = $route->allowsTrashedBindings();
        $out[] = $entry;
    }

    return $out;
}
