<?php

namespace App\Jobs;

use App\Models\Note;
use Illuminate\Bus\Queueable;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Bus\Dispatchable;
use Illuminate\Queue\InteractsWithQueue;
use Illuminate\Queue\SerializesModels;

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

        $note->title = 'seen';
        $note->save();
    }
}
