<?php

namespace App\Http\Controllers;

use App\Jobs\MarkNoteSeen;
use App\Models\Note;
use App\Models\Tenant;

class NoteController
{
    public function index()
    {
        return Note::query()->orderBy('id')->get(['id', 'title']);
    }

    public function archive(int $id)
    {
        $note = Note::find($id);
        abort_if($note === null, 404);

        $note->delete();

        return response()->noContent();
    }

    /** In the tenant the access key starts: the job runs in it too. */
    public function seen(int $id)
    {
        MarkNoteSeen::dispatch($id);

        return response()->noContent();
    }

    /** Starts the tenant the path names, then sends the browser to its board. */
    public function board(string $tenant)
    {
        $found = Tenant::find($tenant);
        abort_unless($found !== null, 404);

        tenancy()->initialize($found);

        return redirect()->away(url('/v1/boards/'.$found->getTenantKey()).'?notes='.Note::query()->count());
    }

    /** Outside any tenant: the job runs centrally. */
    public function seenCentral(int $id)
    {
        MarkNoteSeen::dispatch($id);

        return response()->noContent();
    }
}
