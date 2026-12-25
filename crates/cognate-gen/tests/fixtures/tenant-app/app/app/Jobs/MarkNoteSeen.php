<?php

namespace App\Jobs;

use App\Models\Note;
use Illuminate\Bus\Queueable;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Bus\Dispatchable;
use Illuminate\Queue\InteractsWithQueue;
use Illuminate\Queue\SerializesModels;
use RuntimeException;
use Throwable;

/** Marks a note as seen, in the tenant it was queued in (stancl's queue bootstrapper). */
class MarkNoteSeen implements ShouldQueue
{
    use Dispatchable;
    use InteractsWithQueue;
    use Queueable;
    use SerializesModels;

    public function __construct(public int $noteId) {}

    public function handle(): void
    {
        $note = Note::query()->find($this->noteId);
        if ($note === null) {
            return;
        }
        if ($note->title === 'locked') {
            throw new RuntimeException("Note {$this->noteId} is locked.");
        }

        $note->title = 'seen';
        $note->save();
    }

    /** In the job's tenant too: its note says why. */
    public function failed(Throwable $e): void
    {
        $note = Note::query()->find($this->noteId);
        if ($note === null) {
            return;
        }

        $note->title = $e->getMessage();
        $note->save();
    }
}
