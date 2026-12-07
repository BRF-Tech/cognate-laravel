<?php

namespace Tests\Feature;

use Illuminate\Foundation\Testing\DatabaseMigrations;
use Illuminate\Testing\TestResponse;
use Tests\TestCase;

/**
 * php-session-csrf: what PHP answers on the web pages, and the cookies it sends with each answer: the session
 * cookie and XSRF-TOKEN on every response of the `web` group, none on the `api` group's. Each test
 * makes one request (the differential test replays it on the generated Rust app). Laravel never
 * checks the CSRF token in tests (`runningUnitTests()`); the token cases run against the served
 * app (crates/cognate-gen/tests/fixtures/observatory-app/csrf-cases.json).
 */
class ObservatoryTest extends TestCase
{
    use DatabaseMigrations;

    public function test_the_log_page_holds_the_session_token_in_its_form(): void
    {
        $response = $this->get('/')
            ->assertOk()
            ->assertSee('Observations: 0')
            ->assertSee('<input type="hidden" name="_token" value="'.session()->token().'" autocomplete="off">', false)
            ->assertSee('<meta name="csrf-token" content="'.session()->token().'">', false);
        $this->assertBothCookies($response);
    }

    public function test_an_observation_is_logged(): void
    {
        $response = $this->postJson('/observations', ['target' => 'Vega'])
            ->assertCreated()
            ->assertContent('{"logged":"Vega"}');
        $this->assertBothCookies($response);
        $this->assertDatabaseHas('observations', ['target' => 'Vega']);
    }

    public function test_an_observation_without_a_target_is_refused(): void
    {
        // abort()'s JSON, pretty-printed by the exception handler.
        $response = $this->postJson('/observations', [])
            ->assertUnprocessable()
            ->assertContent("{\n    \"message\": \"A target is needed.\"\n}");
        $this->assertBothCookies($response);
    }

    public function test_the_chart_page(): void
    {
        $response = $this->get('/charts?b=2&a=1')
            ->assertOk()
            ->assertContent('{"chart":"north"}');
        $this->assertBothCookies($response);
    }

    public function test_the_observer_is_kept_in_the_session(): void
    {
        $response = $this->get('/observers/ada')
            ->assertOk()
            ->assertContent('{"observer":"ada"}')
            ->assertSessionHas('observer', 'ada');
        $this->assertBothCookies($response);
    }

    public function test_the_observer_leaves(): void
    {
        $response = $this->get('/observers/leave')
            ->assertOk()
            ->assertContent('{"left":true}')
            ->assertSessionMissing('observer');
        $this->assertBothCookies($response);
    }

    public function test_the_beacon_answers_options(): void
    {
        $response = $this->call('OPTIONS', '/beacon')
            ->assertOk()
            ->assertContent('{"beacon":"on"}');
        $this->assertBothCookies($response);
    }

    public function test_a_note_is_flashed_for_the_next_page(): void
    {
        $response = $this->get('/notes/clear-skies')
            ->assertRedirect('http://localhost')
            ->assertSessionHas('status', 'clear-skies');
        $this->assertBothCookies($response);
    }

    public function test_a_hook_under_an_excluded_path_is_received(): void
    {
        $response = $this->post('/hooks/north')
            ->assertOk()
            ->assertContent('{"received":"north"}');
        $this->assertBothCookies($response);
    }

    public function test_the_telescope_feed_runs_without_the_csrf_middleware(): void
    {
        $this->post('/feeds/telescope')
            ->assertOk()
            ->assertContent('{"feed":"telescope"}')
            ->assertCookie((string) config('session.cookie'))
            ->assertCookieMissing('XSRF-TOKEN');
    }

    public function test_a_relay_in_a_group_without_the_csrf_middleware(): void
    {
        $this->post('/relays/north')
            ->assertOk()
            ->assertContent('{"relay":"north"}')
            ->assertCookie((string) config('session.cookie'))
            ->assertCookieMissing('XSRF-TOKEN');
    }

    public function test_the_mirror_on_a_computed_uri_without_the_csrf_middleware(): void
    {
        $this->post('/mirror')
            ->assertOk()
            ->assertContent('{"mirror":true}')
            ->assertCookie((string) config('session.cookie'))
            ->assertCookieMissing('XSRF-TOKEN');
    }

    public function test_the_api_sends_no_cookies(): void
    {
        $this->getJson('/api/observations')
            ->assertOk()
            ->assertContent('{"count":0}')
            ->assertCookieMissing((string) config('session.cookie'))
            ->assertCookieMissing('XSRF-TOKEN');
    }

    private function assertBothCookies(TestResponse $response): void
    {
        $response->assertCookie((string) config('session.cookie'))->assertCookie('XSRF-TOKEN');
        $this->assertSame('observatory_fixture_session', config('session.cookie'));
    }
}
