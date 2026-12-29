<?php

namespace Tests\Feature;

use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Route;
use Illuminate\Testing\TestResponse;
use Cognate\Bridge\Connector\RoutingTable;
use Cognate\Bridge\Http\ForwardedRequests;
use Cognate\Bridge\Schema\Canonical;
use Cognate\Bridge\Signer;
use Tests\TestCase;

/**
 * A forward from the connector (docs/connector.md) names the signed routing table it was
 * matched with and the PHP route, or a fallback: PHP accepts it by that table, not by its prefix
 * list, and only when its own router matches the same route, before that route's middleware or
 * handler runs. Every refusal is a signed 409 with an `error` directive.
 */
class ConnectorForwardTest extends TestCase
{
    use RefreshDatabase;

    /** How many times the probe routes' handlers ran. */
    public static int $ran = 0;

    private string $dir;

    protected function setUp(): void
    {
        parent::setUp();
        self::$ran = 0;
        RoutingTable::flush();
        $this->dir = sys_get_temp_dir().'/cognate-connector-'.bin2hex(random_bytes(4));
        mkdir($this->dir);
        Route::middleware('web')->group(function (): void {
            Route::get('/connector/a', static function () {
                self::$ran++;

                return response('a');
            });
            Route::get('/connector/b', static function () {
                self::$ran++;

                return response('b');
            });
        });
    }

    /**
     * Writes a signed table and returns [path, version, digest].
     *
     * @param  array<string, string>  $owners  route ID => owner
     * @return array{0: string, 1: int, 2: string}
     */
    private function table(array $owners, int $version = 1, ?string $appKey = null): array
    {
        $routes = [];
        $order = 0;
        foreach ($owners as $id => $owner) {
            [$methods, $uri] = explode(' ', $id, 2);
            $routes[] = [
                'id' => $id, 'order' => $order++, 'methods' => explode('|', $methods), 'domain' => null,
                'uri' => $uri, 'scheme' => null, 'regex' => '(?s)^/'.preg_quote($uri).'$', 'host_regex' => null,
                'approx' => false, 'session' => true, 'owner' => $owner,
            ];
        }
        $table = json_decode((string) json_encode([
            'format' => 'cognate.routes/1', 'version' => $version, 'issued_at' => '2026-12-06T12:00:00Z',
            'generator' => ['name' => 'cognate-gen', 'version' => '0.0.1'], 'target' => 'rust',
            'apps' => ['php' => ['via' => 'forward', 'url' => 'unix:///run/php.sock', 'prefix' => '_cognate-bridge'],
                'rust' => ['via' => 'upstream', 'url' => 'http://127.0.0.1:8081', 'audience' => 'laravel-rust']],
            'prefixes' => [], 'routes' => $routes, 'unmatched' => 'php',
        ], JSON_THROW_ON_ERROR), false);
        $digest = 'sha256:'.hash('sha256', Canonical::encode($table));
        $table->digest = $digest;
        $table->signature = Signer::sign(Signer::deriveKey($appKey ?? (string) config('app.key'), Signer::TABLE_CONTEXT), Signer::tablePayload($digest));
        $path = $this->dir.'/routes-'.$version.'.json';
        file_put_contents($path, json_encode($table, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE));

        return [$path, $version, $digest];
    }

    /**
     * @param  array{0: string, 1: int, 2: string}  $table
     * @param  array<string, mixed>  $routing
     */
    private function routed(string $target, array $table, array $routing, ?string &$nonce = null): TestResponse
    {
        return $this->forward('GET', $target, ['table' => ['version' => $table[1], 'digest' => $table[2]], 'replayable' => true] + $routing, nonce: $nonce);
    }

    /**
     * The refusal's directive, verified under the bridge key for the forward's nonce.
     *
     * @return array<string, mixed>
     */
    private function directive(TestResponse $response, string $nonce): array
    {
        $response->assertStatus(409);
        $header = (string) $response->headers->get('X-Cognate-Directive');
        $signature = (string) $response->headers->get('X-Cognate-Directive-Signature');
        $this->assertSame(Signer::sign(Signer::deriveKey((string) config('app.key')), Signer::directivePayload($nonce, 409, $header)), $signature);
        $this->assertSame(Signer::sign(Signer::deriveKey((string) config('app.key')), Signer::forwardResponsePayload($nonce, 409)), $response->headers->get('X-Cognate-Bridge-Signature'));

        return json_decode((string) base64_decode(strtr($header, '-_', '+/')), true, 4, JSON_THROW_ON_ERROR);
    }

    public function test_a_routed_forward_reaches_the_route_the_table_names(): void
    {
        $table = $this->table(['GET|HEAD connector/a' => 'php', 'GET|HEAD connector/b' => 'php']);
        config(['cognate-bridge.connector.table' => $table[0]]);

        $this->routed('/connector/a', $table, ['route' => 'GET|HEAD connector/a'])->assertOk()->assertSee('a');
        $this->assertSame(1, self::$ran);
    }

    public function test_a_route_php_matches_differently_is_refused_before_its_handler_runs(): void
    {
        $table = $this->table(['GET|HEAD connector/a' => 'php', 'GET|HEAD connector/b' => 'php']);
        config(['cognate-bridge.connector.table' => $table[0]]);

        $directive = $this->directive($this->routed('/connector/a', $table, ['route' => 'GET|HEAD connector/b'], $nonce), $nonce);
        $this->assertSame(['code' => 'route_mismatch', 'expected' => 'GET|HEAD connector/b', 'kind' => 'error', 'matched' => 'GET|HEAD connector/a', 'v' => 1], $directive);
        $this->assertSame(0, self::$ran);

        $directive = $this->directive($this->routed('/connector/missing', $table, ['route' => 'GET|HEAD connector/a'], $nonce), $nonce);
        $this->assertSame(['code' => 'route_mismatch', 'expected' => 'GET|HEAD connector/a', 'kind' => 'error', 'v' => 1], $directive);
    }

    public function test_a_table_this_app_doesnt_have_is_refused(): void
    {
        $table = $this->table(['GET|HEAD connector/a' => 'php']);
        $this->assertSame('table_unknown', $this->directive($this->routed('/connector/a', $table, ['route' => 'GET|HEAD connector/a'], $nonce), $nonce)['code']);

        $other = $this->table(['GET|HEAD connector/a' => 'php'], 2);
        config(['cognate-bridge.connector.table' => $other[0]]);
        $this->assertSame('table_unknown', $this->directive($this->routed('/connector/a', $table, ['route' => 'GET|HEAD connector/a'], $nonce), $nonce)['code']);

        // Signed under another APP_KEY: never loaded.
        $forged = $this->table(['GET|HEAD connector/a' => 'php'], 3, 'base64:ICEiIyQlJicoKSorLC0uLzAxMjM0NTY3ODk6Ozw9Pj8=');
        config(['cognate-bridge.connector.table' => $forged[0]]);
        $this->assertSame('table_unknown', $this->directive($this->routed('/connector/a', $forged, ['route' => 'GET|HEAD connector/a'], $nonce), $nonce)['code']);
        $this->assertSame(0, self::$ran);
    }

    public function test_the_previous_table_is_accepted_while_a_deploy_rolls(): void
    {
        $old = $this->table(['GET|HEAD connector/a' => 'php'], 1);
        $new = $this->table(['GET|HEAD connector/a' => 'php', 'GET|HEAD connector/b' => 'php'], 2);
        config(['cognate-bridge.connector.table' => $new[0], 'cognate-bridge.connector.previous_table' => $old[0]]);

        $this->routed('/connector/a', $old, ['route' => 'GET|HEAD connector/a'])->assertOk();
        $this->routed('/connector/b', $new, ['route' => 'GET|HEAD connector/b'])->assertOk();
    }

    public function test_a_route_the_table_doesnt_give_php_is_refused(): void
    {
        $table = $this->table(['GET|HEAD connector/a' => 'rust']);
        config(['cognate-bridge.connector.table' => $table[0]]);

        $directive = $this->directive($this->routed('/connector/a', $table, ['route' => 'GET|HEAD connector/a'], $nonce), $nonce);
        $this->assertSame(['code' => 'route_not_php', 'expected' => 'GET|HEAD connector/a', 'kind' => 'error', 'v' => 1], $directive);
        $this->assertSame('route_not_php', $this->directive($this->routed('/connector/a', $table, ['route' => 'GET|HEAD connector/nowhere'], $nonce), $nonce)['code']);
        $this->assertSame(0, self::$ran);
    }

    public function test_a_fallback_is_php_s_without_the_prefix_list(): void
    {
        $table = $this->table(['GET|HEAD connector/a' => 'rust']);
        config(['cognate-bridge.connector.table' => $table[0], 'cognate-bridge.forward.prefixes' => []]);

        foreach (['unmatched', 'approx', 'prefix', 'reroute:flash_pending'] as $fallback) {
            $this->routed('/connector/a', $table, ['fallback' => $fallback])->assertOk();
        }
        $this->assertSame(4, self::$ran);

        // Without a table, the prefix list decides as before.
        $this->forward('GET', '/connector/a')->assertStatus(404)->assertJsonPath('error.code', 'not_forwarded');
    }

    public function test_a_route_without_a_table_is_accepted_by_the_route_list(): void
    {
        Route::post('/connector/a', static function () {
            self::$ran++;

            return response('saved');
        });
        config(['cognate-bridge.forward.prefixes' => [], 'cognate-bridge.forward.routes' => ['POST connector/a', 'GET|HEAD connector/b']]);

        $this->forward('POST', '/connector/a', ['route' => 'POST connector/a'])->assertOk()->assertSee('saved');
        $this->assertSame(1, self::$ran);

        // The same path's GET isn't listed, whether the forward names it, another route or none.
        $directive = $this->directive($this->forward('GET', '/connector/a', ['route' => 'GET|HEAD connector/a'], nonce: $nonce), $nonce);
        $this->assertSame(['code' => 'route_not_php', 'expected' => 'GET|HEAD connector/a', 'kind' => 'error', 'v' => 1], $directive);
        $directive = $this->directive($this->forward('GET', '/connector/a', ['route' => 'POST connector/a'], nonce: $nonce), $nonce);
        $this->assertSame(['code' => 'route_mismatch', 'expected' => 'POST connector/a', 'kind' => 'error', 'matched' => 'GET|HEAD connector/a', 'v' => 1], $directive);
        $this->forward('GET', '/connector/a')->assertStatus(404)->assertJsonPath('error.code', 'not_forwarded');
        $this->forward('GET', '/connector/../connector/b', ['route' => 'GET|HEAD connector/b'])->assertStatus(400);
        $this->assertSame(1, self::$ran);

        // An answer PHP gives before its router matches a route is PHP's own.
        $this->forward('GET', '/connector/missing', ['route' => 'GET|HEAD connector/b'])->assertStatus(404);

        // The sender can't tell the route: PHP's router finds it, and it must be a listed one.
        $this->forward('POST', '/connector/a', ['fallback' => 'approx'])->assertOk()->assertSee('saved');
        $this->assertSame(2, self::$ran);
        $directive = $this->directive($this->forward('GET', '/connector/a', ['fallback' => 'approx'], nonce: $nonce), $nonce);
        $this->assertSame(['code' => 'route_mismatch', 'kind' => 'error', 'matched' => 'GET|HEAD connector/a', 'v' => 1], $directive);
        $this->forward('DELETE', '/connector/a', ['fallback' => 'unmatched'])->assertStatus(405);
        $this->forward('OPTIONS', '/connector/a', ['fallback' => 'unmatched'])->assertOk()->assertHeader('Allow', 'GET,HEAD,POST');
        $this->forward('POST', '/connector/a', ['fallback' => 'prefix'])->assertStatus(400);
        $this->assertSame(2, self::$ran);
    }

    public function test_a_path_computed_from_the_app_key_is_named_by_its_placeholder(): void
    {
        $livewire = trim(ForwardedRequests::livewirePrefix((string) config('app.key')), '/');
        foreach ([$livewire.'/probe', 'livewire-00000000/probe', 'files/k1/probe', 'files/k1/other'] as $uri) {
            Route::post($uri, static function () {
                self::$ran++;

                return response('ran');
            });
        }
        $named = 'POST livewire-@livewire_key@/probe';
        [$path, $version, $digest] = $this->table([$named => 'php']);
        config([
            'cognate-bridge.connector.table' => $path,
            'cognate-bridge.forward.prefixes' => [],
            'cognate-bridge.forward.routes' => [$named, 'POST files/@app_key@/probe'],
        ]);
        $table = ['table' => ['version' => $version, 'digest' => $digest], 'replayable' => true];

        foreach ([[], $table] as $with) {
            self::$ran = 0;
            $this->forward('POST', '/'.$livewire.'/probe', $with + ['route' => $named])->assertOk()->assertSee('ran');
            $this->forward('POST', '/livewire-00000000/probe', $with + ['route' => $named])->assertStatus(409);
            $this->assertSame(1, self::$ran);
        }
        $this->forward('POST', '/files/k1/probe', ['fallback' => 'approx'])->assertOk();
        $this->forward('POST', '/files/k1/other', ['fallback' => 'approx'])->assertStatus(409);
        $this->assertSame(2, self::$ran);
    }

    public function test_every_way_in_is_checked_before_the_route_runs(): void
    {
        Route::post('/connector/a', static function (Request $request) {
            self::$ran++;

            return response()->json([$request->input('a'), $request->header('X-Unlisted')]);
        });
        [$path, $version, $digest] = $this->table(['POST connector/a' => 'php']);
        config([
            'cognate-bridge.connector.table' => $path,
            'cognate-bridge.forward.prefixes' => ['/connector'],
            'cognate-bridge.forward.routes' => ['POST connector/a'],
        ]);
        $table = ['table' => ['version' => $version, 'digest' => $digest], 'replayable' => true];

        $ways = [
            'a prefix' => [],
            'a listed route' => ['route' => 'POST connector/a'],
            'a listed fallback' => ['fallback' => 'approx'],
            'the table' => $table + ['route' => 'POST connector/a'],
            'the table\'s fallback' => $table + ['fallback' => 'unmatched'],
        ];
        foreach ($ways as $way => $envelope) {
            $send = fn (string $type, string $body): TestResponse => $this->forward(
                'POST', '/connector/a', $envelope, ['X-Unlisted' => '1'], $body, ['CONTENT_TYPE' => $type],
            );
            self::$ran = 0;
            $this->assertSame(400, $send('application/json', '{"a": 1')->getStatusCode(), $way);
            $this->assertSame(400, $send('application/x-www-form-urlencoded', 'a=%zz')->getStatusCode(), $way);
            $this->assertSame(415, $send('text/plain', 'a')->getStatusCode(), $way);
            $this->assertSame(0, self::$ran, $way);
            $answer = $send('application/json', '{"a": 1}');
            $this->assertSame([200, '[1,null]'], [$answer->getStatusCode(), $answer->getContent()], $way);
            $this->assertSame(1, self::$ran, $way);
        }
    }

    public function test_routing_fields_without_a_table_or_with_bad_values_are_refused(): void
    {
        $table = $this->table(['GET|HEAD connector/a' => 'php']);
        config(['cognate-bridge.connector.table' => $table[0], 'cognate-bridge.forward.prefixes' => ['/connector']]);

        $this->forward('GET', '/connector/a', ['fallback' => 'unmatched'])->assertStatus(400);
        $this->routed('/connector/a', $table, ['route' => 'GET|HEAD connector/a', 'fallback' => 'approx'])->assertStatus(400);
        $this->routed('/connector/a', $table, [])->assertStatus(400);
        $this->routed('/connector/a', $table, ['fallback' => 'elsewhere'])->assertStatus(400);
        $this->forward('GET', '/connector/a', ['table' => ['version' => '1', 'digest' => $table[2]], 'route' => 'GET|HEAD connector/a'])->assertStatus(400);
        $this->forward('GET', '/connector/a', ['table' => ['version' => 1, 'digest' => 'md5:x'], 'route' => 'GET|HEAD connector/a'])->assertStatus(400);
        $this->forward('GET', '/connector/a', ['replay' => ['token' => 't', 'reconnect' => 'yes']])->assertStatus(400);
        $this->assertSame(0, self::$ran);

        // Dot segments stay refused whatever the table says.
        $this->routed('/connector/../connector/a', $table, ['fallback' => 'unmatched'])->assertStatus(400);
    }
}
