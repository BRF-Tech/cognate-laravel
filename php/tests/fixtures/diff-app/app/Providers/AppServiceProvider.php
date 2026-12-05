<?php

namespace App\Providers;

use App\Models\Note;
use App\Models\User;
use Illuminate\Database\Eloquent\Relations\Relation;
use Illuminate\Support\ServiceProvider;

class AppServiceProvider extends ServiceProvider
{
    public function boot(): void
    {
        // Morph aliases: activities.subject_type holds "note", not App\Models\Note.
        Relation::enforceMorphMap(['note' => Note::class, 'user' => User::class]);
    }
}
