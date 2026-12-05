<?php

namespace App\Observers;

use App\Models\ChangeEntry;
use Illuminate\Database\Eloquent\Model;

/** Registered on several models from one loop in AppServiceProvider. */
class ChangeLog
{
    public function created(Model $model): void
    {
        ChangeEntry::query()->create([
            'subject_type' => $model::class,
            'subject_id' => (string) $model->getKey(),
        ]);
    }
}
