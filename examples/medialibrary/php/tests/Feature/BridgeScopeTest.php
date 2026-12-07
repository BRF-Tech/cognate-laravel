<?php

namespace Tests\Feature;

use Illuminate\Foundation\Testing\RefreshDatabase;
use Cognate\Bridge\Peer\Scope;
use Tests\TestCase;

/**
 * A call's signed scope on PHP's own `POST call` (docs/bridge-peers.md, "Call chains"): a
 * deadline already passed and a chain that names PHP are refused before the method runs, and a
 * malformed scope is a bad request.
 */
class BridgeScopeTest extends TestCase
{
    use RefreshDatabase;

    /**
     * @param  array<string, mixed>|null  $scope
     */
    private function whoami(?array $scope): \Illuminate\Testing\TestResponse
    {
        $body = ['service' => 'account', 'method' => 'whoami', 'args' => new \stdClass];
        if ($scope !== null) {
            $body['scope'] = $scope;
        }

        return $this->bridge('POST', 'call', $body);
    }

    public function test_a_call_with_a_scope_runs_as_before(): void
    {
        $this->whoami(null)->assertOk()->assertJson(['ok' => true, 'result' => null]);
        $this->whoami(['chain' => ['go'], 'deadline' => Scope::nowMs() + 5000])->assertOk()->assertJson(['ok' => true, 'result' => null]);
        $this->whoami(['chain' => ['rust', 'go']])->assertOk();
        $this->assertNull(Scope::current(), 'the scope ends with the call');
    }

    public function test_a_loop_and_a_passed_deadline_are_refused(): void
    {
        $this->whoami(['chain' => ['php']])->assertStatus(508)->assertJsonPath('error.code', 'peer_loop')->assertHeader('X-Cognate-Bridge-Signature');
        $this->whoami(['chain' => ['go', 'php']])->assertStatus(508);
        $this->whoami(['deadline' => Scope::nowMs() - 1000])->assertStatus(504)->assertJsonPath('error.code', 'deadline_exceeded');
    }

    public function test_a_malformed_scope_is_a_bad_request(): void
    {
        foreach ([['deadline' => 'soon'], ['chain' => 'go'], ['chain' => ['Go']], ['later' => 1], ['chain' => array_fill(0, 17, 'go')], 'go'] as $scope) {
            $body = ['service' => 'account', 'method' => 'whoami', 'args' => new \stdClass, 'scope' => $scope];
            $this->bridge('POST', 'call', $body)->assertStatus(400)->assertJsonPath('error.code', 'bad_request');
        }
    }

    public function test_scope_accept_puts_php_last_in_the_chain(): void
    {
        $this->assertNull(Scope::accept(null));
        $this->assertSame(['chain' => ['rust', 'php'], 'deadline' => 9_000], Scope::accept(['chain' => ['rust'], 'deadline' => 9_000], 1_000));
        $this->assertSame(['chain' => ['php'], 'deadline' => null], Scope::accept([]));
    }
}
