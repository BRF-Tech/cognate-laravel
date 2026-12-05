<?php

namespace Tests\Support;

use Illuminate\Contracts\Support\DeferrableProvider;
use Illuminate\Support\ServiceProvider;

/**
 * A deferred provider that merges config: it registers after the app booted (a test's console
 * kernel bootstrap loads it right then, a served request when `note.exports` is first resolved).
 * The recorder must not take its config for a test's change.
 */
class NoteExportsServiceProvider extends ServiceProvider implements DeferrableProvider
{
    public function register(): void
    {
        $this->mergeConfigFrom(__DIR__.'/note-exports.php', 'note_exports');
        $this->app->singleton('note.exports', static fn ($app): array => [
            'format' => (string) $app['config']->get('note_exports.format'),
            'columns' => (array) $app['config']->get('note_exports.columns'),
        ]);
    }

    /**
     * @return list<string>
     */
    public function provides(): array
    {
        return ['note.exports'];
    }
}
