<?php

namespace App\Jobs;

use App\Models\Trashlet;
use Illuminate\Bus\Queueable;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Bus\Dispatchable;
use Illuminate\Queue\InteractsWithQueue;
use Illuminate\Queue\SerializesModels;

/** Renames a row of a model with own SoftDeletes: PHP's find() skips a trashed row. */
class RenameTrashlet implements ShouldQueue
{
    use Dispatchable;
    use InteractsWithQueue;
    use Queueable;
    use SerializesModels;

    public function __construct(public int $trashletId) {}

    public function handle(): void
    {
        $trashlet = Trashlet::query()->find($this->trashletId);
        if ($trashlet === null) {
            return;
        }

        $trashlet->code = 'renamed';
        $trashlet->save();
    }
}
