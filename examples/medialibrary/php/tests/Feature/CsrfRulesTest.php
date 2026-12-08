<?php

namespace Tests\Feature;

use Illuminate\Http\Request;
use Illuminate\Http\Response;
use Illuminate\Session\ArraySessionHandler;
use Illuminate\Session\Store;
use Illuminate\Session\TokenMismatchException;
use Tests\TestCase;

/**
 * The shared CSRF rules (php/tests/fixtures/csrf-rules.json): each case is a request to the `web`
 * group's CSRF middleware, answered by the installed Laravel's own class. Laravel 13's
 * `PreventRequestForgery::handle` (`Foundation/Http/Middleware/PreventRequestForgery.php:95-112`)
 * lets a request through on its `Sec-Fetch-Site` header (`hasValidOrigin`, `:143-160`) before
 * the token; Laravel 12's `VerifyCsrfToken::handle` (`VerifyCsrfToken.php:79-95`) has the token
 * only. Both generators check a request by the column of the app's own major (their runtimes'
 * tests carry the same table), so this test keeps the table PHP's on each major the bridge
 * workflow runs.
 *
 * COGNATE_CSRF_RULES_WRITE=1 writes the installed major's column instead of comparing (run it on
 * Laravel 13, then on Laravel 12, as `composer update --with laravel/framework:12.*` installs it).
 */
class CsrfRulesTest extends TestCase
{
    private const RULES = __DIR__.'/../../../../../php/tests/fixtures/csrf-rules.json';

    private const PREVENT_REQUEST_FORGERY = 'Illuminate\Foundation\Http\Middleware\PreventRequestForgery';

    private const VERIFY_CSRF_TOKEN = 'Illuminate\Foundation\Http\Middleware\VerifyCsrfToken';

    private const SESSION_TOKEN = 'csrfrulescsrfrulescsrfrulescsrfrules0042';

    protected function tearDown(): void
    {
        $class = self::middleware();
        if (method_exists($class, 'flushState')) {
            $class::flushState();
        }

        parent::tearDown();
    }

    public function test_the_installed_laravels_csrf_middleware_answers_each_case_as_the_table_says(): void
    {
        $major = (int) explode('.', app()->version())[0];
        $this->assertContains($major, [12, 13], 'the table has the columns of Laravel 12 and 13');
        $column = 'laravel'.$major;
        $write = getenv('COGNATE_CSRF_RULES_WRITE') === '1';
        $rules = is_file(self::RULES) ? json_decode((string) file_get_contents(self::RULES), true) : null;
        $cases = $write ? self::cases($rules['cases'] ?? []) : $rules['cases'];

        foreach ($cases as $i => $case) {
            $got = $this->answer($case);
            if ($write) {
                $cases[$i][$column] = $got;
            } else {
                $this->assertSame($case[$column], $got, json_encode($case));
            }
        }

        if ($write) {
            $rules = [
                'format' => 'cognate.csrf-rules/1',
                'about' => 'The web group\'s CSRF middleware, per Laravel major: what Laravel 12\'s VerifyCsrfToken::handle (VerifyCsrfToken.php:79-95: the token only) and Laravel 13\'s PreventRequestForgery::handle (PreventRequestForgery.php:95-112: Sec-Fetch-Site first, hasValidOrigin :143-160, then the token) answer to each request: pass, 419 (TokenMismatchException) or 403 (OriginMismatchException); null where the major has no such configuration. `config` is the class\'s static configuration (allowSameSite(), useOriginOnly(), Laravel 13 only); `sec_fetch_site` the header (null: not sent); `token` the request\'s `_token` against the session\'s (none, valid, wrong). Written and checked by examples/medialibrary/php/tests/Feature/CsrfRulesTest.php on each major; the Rust runtime (php_session.rs) and the Go runtime (php_test.go) carry the same table.',
                'produced' => array_merge($rules['produced'] ?? [], [$column => app()->version()]),
                'cases' => $cases,
            ];
            file_put_contents(self::RULES, json_encode($rules, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES)."\n");
            $this->markTestSkipped("wrote the Laravel $major column of ".realpath(self::RULES));
        }
    }

    /**
     * The request matrix, keeping the columns already written.
     *
     * @param  list<array<string, mixed>>  $existing
     * @return list<array<string, mixed>>
     */
    private static function cases(array $existing): array
    {
        $out = [];
        foreach (['default', 'allow_same_site', 'origin_only', 'origin_only_allow_same_site'] as $config) {
            foreach (['GET', 'POST'] as $method) {
                foreach ([null, 'same-origin', 'same-site', 'cross-site', 'none'] as $site) {
                    foreach ($method === 'GET' ? ['none'] : ['none', 'valid', 'wrong'] as $token) {
                        $case = ['config' => $config, 'method' => $method, 'sec_fetch_site' => $site, 'token' => $token];
                        $old = array_values(array_filter($existing, static fn (array $e): bool => array_intersect_key($e, $case) === $case));
                        $out[] = $case + ['laravel12' => $old[0]['laravel12'] ?? null, 'laravel13' => $old[0]['laravel13'] ?? null];
                    }
                }
            }
        }

        return $out;
    }

    /**
     * The installed major's answer to a case: `pass`, `419`, `403`, or null when the major has
     * no such configuration.
     *
     * @param  array<string, mixed>  $case
     */
    private function answer(array $case): ?string
    {
        $class = self::middleware();
        if (method_exists($class, 'flushState')) {
            $class::flushState();
        }
        if ($case['config'] !== 'default' && ! method_exists($class, 'useOriginOnly')) {
            return null;
        }
        if (str_contains($case['config'], 'allow_same_site')) {
            $class::allowSameSite(true);
        }
        if (str_starts_with($case['config'], 'origin_only')) {
            $class::useOriginOnly(true);
        }

        $session = new Store('csrf_rules', new ArraySessionHandler(120));
        $session->start();
        $session->put('_token', self::SESSION_TOKEN);
        $input = match ($case['token']) {
            'valid' => ['_token' => self::SESSION_TOKEN],
            'wrong' => ['_token' => 'not-the-session-token'],
            default => [],
        };
        $request = Request::create('/csrf-rules', $case['method'], $input);
        if ($case['sec_fetch_site'] !== null) {
            $request->headers->set('Sec-Fetch-Site', $case['sec_fetch_site']);
        }
        $request->setLaravelSession($session);

        // The middleware skips its check while the app runs its unit tests (runningUnitTests()).
        $env = $this->app['env'];
        $this->app['env'] = 'local';
        try {
            $this->app->make($class)->handle($request, static fn () => new Response('passed'));

            return 'pass';
        } catch (TokenMismatchException) {
            return '419';
        } catch (\Throwable $e) {
            if ($e::class === 'Illuminate\Http\Exceptions\OriginMismatchException') {
                return '403';
            }
            throw $e;
        } finally {
            $this->app['env'] = $env;
        }
    }

    /**
     * Laravel 13's PreventRequestForgery, Laravel 12's VerifyCsrfToken (named as text, so the
     * other major's class is never loaded).
     *
     * @return class-string
     */
    private static function middleware(): string
    {
        return class_exists(self::PREVENT_REQUEST_FORGERY) ? self::PREVENT_REQUEST_FORGERY : self::VERIFY_CSRF_TOKEN;
    }
}
