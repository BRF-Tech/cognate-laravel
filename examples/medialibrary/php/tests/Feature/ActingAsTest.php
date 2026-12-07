<?php

namespace Tests\Feature;

use App\Models\Post;
use App\Models\User;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Cognate\Bridge\Signer;
use Tests\TestCase;

/**
 * `acting_as`: a call names the user it runs as in its signed body; PHP sets that user on the
 * guard for the call only, policies apply, and nothing else can choose or keep the user.
 */
class ActingAsTest extends TestCase
{
    use RefreshDatabase;

    private User $ada;

    private User $bob;

    private Post $post;

    protected function setUp(): void
    {
        parent::setUp();
        $this->ada = User::query()->create(['name' => 'Ada', 'email' => 'ada@example.com', 'password' => 'secret-password']);
        $this->bob = User::query()->create(['name' => 'Bob', 'email' => 'bob@example.com', 'password' => 'secret-password']);
        $this->post = Post::query()->create(['title' => 'Ada\'s post', 'user_id' => $this->ada->id]);
    }

    public function test_a_call_without_acting_as_is_a_guest(): void
    {
        $this->call_('whoami')->assertOk()->assertExactJson(['ok' => true, 'result' => null]);
    }

    public function test_a_call_runs_as_the_user_it_names_and_only_for_that_call(): void
    {
        $this->call_('whoami', [], ['id' => $this->ada->id])->assertOk()->assertJsonPath('result', $this->ada->id);
        $this->call_('whoami', [], ['guard' => 'web', 'id' => $this->bob->id])->assertOk()->assertJsonPath('result', $this->bob->id);
        // The same application handles the next request (as a worker does): it is a guest again.
        $this->call_('whoami')->assertOk()->assertJsonPath('result', null);
        $this->assertNull(auth()->user());
    }

    public function test_policies_see_the_acting_user(): void
    {
        $this->call_('renamePost', ['post' => ['type' => 'post', 'id' => $this->post->id], 'title' => 'Renamed by Ada'], ['id' => $this->ada->id])
            ->assertOk()->assertJsonPath('result', 'Renamed by Ada');

        $this->call_('renamePost', ['post' => ['type' => 'post', 'id' => $this->post->id], 'title' => 'Bob was here'], ['id' => $this->bob->id])
            ->assertStatus(403)->assertJsonPath('error.code', 'forbidden');
        $this->assertSame('Renamed by Ada', $this->post->fresh()->title);
    }

    public function test_a_method_that_needs_a_user_refuses_a_guest(): void
    {
        $this->call_('renamePost', ['post' => ['type' => 'post', 'id' => $this->post->id], 'title' => 'x'])
            ->assertStatus(401)->assertJsonPath('error.code', 'unauthenticated');
        $schema = $this->bridge('GET', 'schema')->json('result');
        $this->assertSame('required', $schema['services']['account']['methods']['renamePost']['acting_as']);
        $this->assertArrayNotHasKey('acting_as', $schema['services']['account']['methods']['whoami']);
    }

    public function test_an_unknown_user_or_guard_is_refused_never_a_guest(): void
    {
        $this->call_('whoami', [], ['id' => 999])->assertStatus(404)->assertJsonPath('error.code', 'acting_as_not_found');
        $this->call_('whoami', [], ['guard' => 'admin', 'id' => $this->ada->id])->assertStatus(403)->assertJsonPath('error.code', 'guard_not_allowed');
        $this->call_('whoami', [], ['id' => [1]])->assertStatus(422)->assertJsonPath('error.code', 'invalid_acting_as');
        $this->call_('whoami', [], ['id' => 1, 'type' => 'admin'])->assertStatus(422)->assertJsonPath('error.code', 'invalid_acting_as');
    }

    public function test_the_user_cannot_be_forged(): void
    {
        // Changing `acting_as` after signing breaks the signature.
        $signed = ['service' => 'account', 'method' => 'whoami', 'args' => new \stdClass, 'acting_as' => ['id' => $this->bob->id]];
        $sent = ['service' => 'account', 'method' => 'whoami', 'args' => new \stdClass, 'acting_as' => ['id' => $this->ada->id]];
        $timestamp = (string) time();
        $nonce = bin2hex(random_bytes(16));
        $signature = Signer::sign(Signer::deriveKey((string) config('app.key')), Signer::requestPayload('POST', 'call', $timestamp, $nonce, json_encode($signed)));
        $this->unsigned('POST', 'call', json_encode($sent), ['X-Cognate-Bridge-Timestamp' => $timestamp, 'X-Cognate-Bridge-Nonce' => $nonce, 'X-Cognate-Bridge-Signature' => $signature])
            ->assertStatus(401)->assertJsonPath('error.code', 'signature_invalid');

        // A header can't name the user, and neither can the client's own session: the call is a
        // guest unless its signed body says otherwise.
        $this->bridge('POST', 'call', ['service' => 'account', 'method' => 'whoami', 'args' => new \stdClass], ['X-Cognate-Replay-Acting-As' => 'web:'.$this->ada->id])
            ->assertOk()->assertJsonPath('result', null);
        $this->actingAs($this->ada);
        $this->call_('whoami')->assertOk()->assertJsonPath('result', null);
    }

    public function test_idempotency_keys_are_scoped_to_the_acting_user(): void
    {
        $key = 'same-key-'.bin2hex(random_bytes(4));
        $counter = 'acting-'.bin2hex(random_bytes(4));
        $call = fn (int $user) => $this->bridge('POST', 'call', [
            'service' => 'diagnostics', 'method' => 'increment', 'args' => ['name' => $counter], 'acting_as' => ['id' => $user],
        ], ['Idempotency-Key' => $key]);

        $first = $call($this->ada->id)->assertOk()->json('result');
        $call($this->ada->id)->assertOk()->assertHeader('Idempotent-Replayed', 'true')->assertJsonPath('result', $first);
        $call($this->bob->id)->assertOk()->assertHeaderMissing('Idempotent-Replayed')->assertJsonPath('result', $first + 1);
    }

    /**
     * @param  array<string, mixed>  $args
     * @param  array<string, mixed>|null  $actingAs
     */
    private function call_(string $method, array $args = [], ?array $actingAs = null): \Illuminate\Testing\TestResponse
    {
        $body = ['service' => 'account', 'method' => $method, 'args' => $args === [] ? new \stdClass : $args];
        if ($actingAs !== null) {
            $body['acting_as'] = $actingAs;
        }

        return $this->bridge('POST', 'call', $body);
    }
}
