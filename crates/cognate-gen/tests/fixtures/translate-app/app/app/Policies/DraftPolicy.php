<?php

namespace App\Policies;

use App\Models\Post;
use App\Models\User;
use Illuminate\Container\Attributes\Singleton;

/** The container keeps one instance of it (`#[Singleton]`). */
#[Singleton]
class DraftPolicy
{
    public function view(User $user, Post $post): bool
    {
        return ! $post->published;
    }
}
