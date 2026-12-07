<?php

namespace App\Bridge;

use App\Models\Post;
use Illuminate\Support\Facades\Auth;
use Illuminate\Support\Facades\Gate;
use Cognate\Bridge\Expose;

/**
 * `acting_as`: methods that depend on who calls them. The Rust app passes the PhpUser of the
 * request; PHP sets that user on the guard for the call, so Auth and the policies see it.
 */
#[Expose('account')]
final class AccountService
{
    /**
     * Who the call runs as: the user's ID, or null for a guest.
     */
    #[Expose(idempotent: true)]
    public function whoami(): ?int
    {
        $id = Auth::id();

        return $id === null ? null : (int) $id;
    }

    /**
     * Rename a post. Only its author may (PostPolicy::update).
     */
    #[Expose(actingAs: 'required')]
    public function renamePost(Post $post, string $title): string
    {
        Gate::authorize('update', $post);
        $post->update(['title' => $title]);

        return $post->title;
    }
}
