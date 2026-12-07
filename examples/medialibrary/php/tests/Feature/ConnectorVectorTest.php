<?php

namespace Tests\Feature;

use Illuminate\Http\Request;
use Illuminate\Routing\Route;
use Illuminate\Routing\RouteCollection;
use Cognate\Bridge\BridgeException;
use Cognate\Bridge\Connector\RoutingTable;
use Cognate\Bridge\Schema\Canonical;
use Cognate\Bridge\Signer;
use Symfony\Component\HttpFoundation\Request as SymfonyRequest;
use Symfony\Component\HttpKernel\Exception\MethodNotAllowedHttpException;
use Symfony\Component\HttpKernel\Exception\NotFoundHttpException;
use Tests\TestCase;

/**
 * The connector's shared vectors (php/tests/fixtures/connector-vectors.json), read by
 * crates/cognate-gen (the table compiler) and go/connector (the matcher) too. Here they are
 * proved against PHP itself: the signatures against Signer and RoutingTable, and every request's
 * `route` against Laravel's own router, as a plain and as a cached (route:cache) collection.
 */
class ConnectorVectorTest extends TestCase
{
    private const VECTORS = __DIR__.'/../../../../../php/tests/fixtures/connector-vectors.json';

    private static function vectors(): \stdClass
    {
        if (! is_file(self::VECTORS)) {
            self::fail('The shared vectors are missing: '.self::VECTORS);
        }

        return json_decode((string) file_get_contents(self::VECTORS), false, 512, JSON_THROW_ON_ERROR);
    }

    public function test_the_table_signature_matches(): void
    {
        $v = self::vectors()->signing;
        $keys = Signer::keys($v->app_key, [], Signer::TABLE_CONTEXT);
        $this->assertSame($v->table->key, bin2hex($keys[0]));

        $content = clone $v->table->signed;
        unset($content->digest, $content->signature);
        $this->assertSame($v->table->canonical, Canonical::encode($content));
        $this->assertSame($v->table->digest, 'sha256:'.hash('sha256', $v->table->canonical));
        $this->assertSame($v->table->signature, Signer::sign($keys[0], Signer::tablePayload($v->table->digest)));

        $raw = json_encode($v->table->signed, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR);
        $table = RoutingTable::parse($raw, $keys);
        $this->assertSame(7, $table->version);
        $this->assertSame('rust', $table->owner('GET|HEAD things/{thing}'));
        $this->assertSame('php', $table->owner('POST things'));
        $this->assertNull($table->owner('GET|HEAD nowhere'));

        $byPrevious = str_replace($v->table->signature, $v->table->signature_previous_key, $raw);
        RoutingTable::parse($byPrevious, Signer::keys($v->app_key, [$v->previous_app_key], Signer::TABLE_CONTEXT));
        $this->expectException(BridgeException::class);
        RoutingTable::parse($byPrevious, $keys);
    }

    public function test_a_changed_table_doesnt_verify(): void
    {
        $v = self::vectors()->signing;
        $keys = Signer::keys($v->app_key, [], Signer::TABLE_CONTEXT);
        $raw = json_encode($v->table->signed, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR);
        $this->expectException(BridgeException::class);
        RoutingTable::parse(str_replace('"owner":"rust"', '"owner":"php"', $raw), $keys);
    }

    public function test_the_directive_signatures_match(): void
    {
        $v = self::vectors()->signing;
        foreach (['reroute', 'error'] as $name) {
            $d = $v->directive->{$name};
            $key = $d->audience === 'php' ? Signer::deriveKey($v->app_key) : Signer::peerKey($v->app_key, $d->audience);
            $this->assertSame($d->key, bin2hex($key), $name);
            $decoded = json_decode($d->json, true, 4, JSON_THROW_ON_ERROR);
            ksort($decoded, SORT_STRING);
            $this->assertSame($d->json, json_encode($decoded, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE), $name);
            $this->assertSame($d->header, rtrim(strtr(base64_encode($d->json), '+/', '-_'), '='), $name);
            $this->assertSame($d->signature, Signer::sign($key, Signer::directivePayload($v->nonce, $d->status, $d->header)), $name);
        }
    }

    /**
     * The vectors' routes in a collection, registered in their order.
     */
    private function collection(): RouteCollection
    {
        $collection = new RouteCollection;
        foreach (self::vectors()->matching->routes as $r) {
            $action = ['uses' => self::class.'@none'];
            if ($r->scheme === 'https') {
                $action[] = 'https';
            }
            $route = new Route($r->methods, $r->uri, $action);
            $route->where((array) $r->wheres);
            if ($r->domain !== null) {
                $route->domain($r->domain);
            }
            if ($r->fallback) {
                $route->fallback();
            }
            $route->setRouter($this->app['router'])->setContainer($this->app);
            $collection->add($route);
        }

        return $collection;
    }

    private static function multipart(string $body, string $boundary): array
    {
        $fields = [];
        foreach (explode('--'.$boundary, $body) as $part) {
            if (! str_contains($part, "\r\n\r\n")) {
                continue;
            }
            [$head, $value] = explode("\r\n\r\n", $part, 2);
            if (preg_match('/; name="([^"]*)"/', $head, $m) === 1 && ! str_contains($head, 'filename')) {
                $fields[$m[1]] = substr($value, 0, -2);
            }
        }

        return $fields;
    }

    private static function request(\stdClass $r): Request
    {
        $server = ['HTTP_HOST' => $r->host, 'REMOTE_ADDR' => '127.0.0.1'];
        if ($r->secure) {
            $server['HTTPS'] = 'on';
        }
        foreach ((array) $r->headers as $name => $value) {
            $server['HTTP_'.strtoupper(str_replace('-', '_', $name))] = $value;
        }
        $parameters = [];
        if ($r->content_type !== null) {
            $server['CONTENT_TYPE'] = $r->content_type;
            // What PHP's SAPI parses into $_POST for a POST: the type up to ';', ',' or ' '.
            $sapi = strtolower((string) preg_split('/[;, ]/', $r->content_type)[0]);
            if ($sapi === 'application/x-www-form-urlencoded') {
                parse_str($r->body, $parameters);
            } elseif ($sapi === 'multipart/form-data' && preg_match('/boundary=([^;]+)/', $r->content_type, $m) === 1) {
                $parameters = self::multipart($r->body, $m[1]);
            }
        }

        return Request::createFromBase(SymfonyRequest::create($r->path, $r->method, $parameters, [], [], $server, $r->body));
    }

    /**
     * The ID of the route a collection matches, or null for none (404, 405, PHP's own OPTIONS).
     *
     * @param  list<string>  $ids
     */
    private static function matched(object $collection, Request $request, array $ids): ?string
    {
        try {
            $id = RoutingTable::routeId($collection->match($request));
        } catch (NotFoundHttpException|MethodNotAllowedHttpException) {
            return null;
        }

        return in_array($id, $ids, true) ? $id : null;
    }

    public function test_the_routes_are_in_php_facts_order(): void
    {
        $routes = self::vectors()->matching->routes;
        $plain = [];
        $fallbacks = [];
        foreach ($this->collection()->getRoutes() as $route) {
            if ($route->isFallback) {
                $fallbacks[] = RoutingTable::routeId($route);
            } else {
                $plain[] = RoutingTable::routeId($route);
            }
        }
        $ids = [];
        foreach ($routes as $r) {
            $ids[$r->order] = $r->id;
        }
        ksort($ids);
        $this->assertSame(array_values($ids), [...$plain, ...$fallbacks]);
    }

    public function test_laravel_s_router_matches_what_the_vectors_say(): void
    {
        Request::enableHttpMethodParameterOverride();
        $v = self::vectors()->matching;
        $ids = [];
        foreach ($v->routes as $r) {
            $ids[] = $r->id;
        }
        $collection = $this->collection();
        $checked = 0;
        foreach ($v->requests as $r) {
            if (! property_exists($r, 'route')) {
                continue;
            }
            $this->assertSame($r->route, self::matched($collection, self::request($r), $ids), $r->method.' '.$r->path.' '.($r->note ?? ''));
            $checked++;
        }
        $this->assertGreaterThan(40, $checked);
    }

    public function test_a_cached_router_matches_every_route_the_connector_names(): void
    {
        Request::enableHttpMethodParameterOverride();
        $v = self::vectors()->matching;
        $ids = [];
        foreach ($v->routes as $r) {
            $ids[] = $r->id;
        }
        $compiled = $this->collection()->toCompiledRouteCollection($this->app['router'], $this->app);
        $named = 0;
        foreach ($v->requests as $r) {
            if (str_starts_with($r->connector, 'php:')) {
                continue;
            }
            $this->assertSame($r->connector, self::matched($compiled, self::request($r), $ids), 'route:cache, '.$r->method.' '.$r->path);
            $named++;
        }
        $this->assertGreaterThan(25, $named);
    }

    public function none(): void
    {
    }
}
