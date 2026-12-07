<?php

namespace Tests\Feature;

use App\Http\Controllers\NoteController;
use App\Models\Note;
use App\Models\User;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Http\UploadedFile;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Storage;
use Tests\TestCase;

class NotesTest extends TestCase
{
    use RefreshDatabase;

    private function user(): User
    {
        return User::create(['name' => 'Ada', 'email' => 'ada@example.test', 'password' => 'fixture-password']);
    }

    private function note(User $user, string $title = 'First'): Note
    {
        return NoteController::create($user, ['title' => $title, 'body' => 'Body of '.$title]);
    }

    public function test_lists_notes(): void
    {
        $user = $this->user();
        $this->note($user, 'One');
        $this->note($user, 'Two');

        $this->getJson('/api/notes')->assertOk()->assertJsonCount(2, 'data')->assertJsonPath('data.1.title', 'Two');
    }

    public function test_shows_a_note(): void
    {
        $note = $this->note($this->user());

        $this->getJson('/api/notes/'.$note->id)->assertOk()->assertJsonPath('data.title', 'First');
    }

    public function test_previews_a_note_with_the_renderer(): void
    {
        // A replay answers the call from the recording (X-Cognate-Replay-Http-Fakes), never the network.
        Http::fake(['preview.test/*' => Http::response('rendered First', 202)]);
        $note = $this->note($this->user());

        $this->postJson('/api/notes/'.$note->id.'/preview')
            ->assertOk()
            ->assertExactJson(['status' => 202, 'body' => 'rendered First']);
        Http::assertSent(fn ($request) => $request->hasHeader('X-Note', (string) $note->id) && $request['title'] === 'First');
    }

    public function test_answers_404_for_a_missing_note(): void
    {
        $this->getJson('/api/notes/999')->assertNotFound();
    }

    public function test_creates_a_note(): void
    {
        $this->travelTo(Carbon::parse('2026-03-04 05:06:07.123456'));
        $user = $this->user();

        $this->actingAs($user)
            ->postJson('/api/notes', ['title' => '  Hello  ', 'body' => 'World'])
            ->assertCreated()
            ->assertJsonPath('data.title', 'Hello')
            ->assertJsonPath('activity.subject_type', 'note');
        $this->assertDatabaseHas('activities', ['subject_type' => 'note', 'description' => 'created']);
    }

    public function test_validates_a_note(): void
    {
        $this->actingAs($this->user())
            ->postJson('/api/notes', ['title' => ''])
            ->assertUnprocessable()
            ->assertJsonValidationErrors('title');
    }

    public function test_guests_cannot_create_notes(): void
    {
        $this->postJson('/api/notes', ['title' => 'Nope'])->assertUnauthorized();
    }

    public function test_updates_a_note(): void
    {
        $user = $this->user();
        $note = $this->note($user);

        $this->actingAs($user)
            ->patchJson('/api/notes/'.$note->id, ['title' => 'Renamed'])
            ->assertOk()
            ->assertJsonPath('data.title', 'Renamed');
    }

    public function test_deletes_a_note(): void
    {
        $user = $this->user();
        $note = $this->note($user);

        $this->actingAs($user)->deleteJson('/api/notes/'.$note->id)->assertNoContent();
        $this->assertModelMissing($note);
    }

    public function test_uploads_an_attachment(): void
    {
        Storage::fake('local');
        $user = $this->user();
        $note = $this->note($user);
        $content = "hello world\n";

        $this->actingAs($user)
            ->post('/api/notes/'.$note->id.'/attachments', [
                'file' => UploadedFile::fake()->createWithContent('notes.txt', $content),
            ], ['Accept' => 'application/json'])
            ->assertCreated()
            ->assertJsonPath('data.size', strlen($content))
            ->assertJsonPath('data.sha256', hash('sha256', $content));
    }

    public function test_shows_the_create_form(): void
    {
        $this->actingAs($this->user())->get('/notes/create')->assertOk()->assertSee('name="_token"', false);
    }

    public function test_creates_a_note_from_the_form_and_shows_it(): void
    {
        $user = $this->user();

        $response = $this->actingAs($user)->post('/notes', ['title' => 'From the form', 'body' => 'Typed in']);
        $response->assertRedirect();
        $this->get((string) $response->headers->get('Location'))->assertOk()->assertSee('From the form');
    }

    public function test_renders_a_note_page(): void
    {
        $note = $this->note($this->user(), 'Page');

        $this->get('/notes/'.$note->id)->assertOk()->assertSee('<h1>Page</h1>', false);
    }

    public function test_redirect_routes_answer_like_the_redirect_controller(): void
    {
        $this->get('/home')->assertStatus(302)->assertHeader('Location', '/');
        $this->get('/drafts')->assertStatus(307)->assertHeader('Location', '/notes/create');
        $this->get('/old-notes/7?page=2')->assertStatus(301)->assertHeader('Location', '/notes/7');
        $this->get('/help')->assertStatus(302)->assertHeader('Location', 'https://docs.example.com/notes?from=app');
        $this->get('/start')->assertStatus(302)->assertHeader('Location', 'notes/create');
        $this->getJson('/api/v1/notes/3')->assertStatus(302)->assertHeader('Location', '/api/notes/3');
        $this->postJson('/api/v1/notes/3')->assertStatus(302);
    }

    public function test_a_demo_only_page_answers_once_the_test_changes_the_config(): void
    {
        $this->get('/demo')->assertNotFound();
        config(['app.env' => 'demo']);
        $this->get('/demo')->assertOk()->assertJson(['demo' => true]);
    }

    public function test_a_secret_config_key_is_recorded_by_name_only(): void
    {
        config(['app.env' => 'local', 'services.billing.secret' => 'fixture-value-never-recorded']);
        $this->get('/demo')->assertOk();
    }

    public function test_a_deferred_provider_the_test_loaded_is_no_config_change(): void
    {
        $this->assertSame('csv', app('note.exports')['format']);
        $this->get('/note-exports/settings')->assertOk()->assertJson(['columns' => ['title', 'updated_at']]);
    }

    public function test_a_storage_path_in_the_config_is_each_copys_own(): void
    {
        config(['filesystems.disks.local.root' => storage_path('app/drafts')]);
        $this->get('/note-drafts/disk')->assertOk()->assertJson(['drafts' => 'drafts']);
    }

    public function test_a_path_outside_the_app_is_recorded_by_name_only(): void
    {
        config(['view.compiled' => sys_get_temp_dir().'/notes-fixture-views']);
        $this->get('/note-exports/settings')->assertOk();
    }
}
