<?php

namespace App\Policies;

use App\Models\Post;
use App\Models\User;

class PostPolicy
{
    /**
     * Only a post's author may change it.
     */
    public function update(User $user, Post $post): bool
    {
        return $post->user_id !== null && (int) $post->user_id === (int) $user->id;
    }
}
