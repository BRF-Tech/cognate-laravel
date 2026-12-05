<?php

namespace App\Policies;

use App\Models\Post;
use App\Models\User;

class PostPolicy
{
    public function view(User $user, Post $post): bool
    {
        return $post->published;
    }

    public function update(User $user, Post $post): bool
    {
        if ($user->id === 1) {
            return true;
        }

        return $post->title !== '' && $user->name === 'editor';
    }
}
