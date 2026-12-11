<?php

namespace App\Http\Controllers;

use App\Models\Lantern;
use App\Models\Post;
use App\Models\Rune;
use App\Models\Totem;
use App\Models\User;

/**
 * Route model binding shapes the facts record: a `{x:col}` field (also on an optional parameter,
 * which route:list prints without the field), a route key from the model or a
 * trait, a binding scoped to its parent, and parameters a router binder resolves.
 */
final class BindingController extends Controller
{
    public function bySlug(Post $post): array
    {
        return ['title' => $post->title];
    }

    public function draft(?Post $post = null): array
    {
        return ['title' => $post?->title];
    }

    public function lantern(Lantern $lantern): array
    {
        return ['key' => $lantern->getKey()];
    }

    public function rune(Rune $rune): array
    {
        return ['key' => $rune->getKey()];
    }

    public function authorPost(User $user, Post $post): array
    {
        return ['title' => $post->title];
    }

    public function totem(Totem $totem): array
    {
        return ['key' => $totem->getKey()];
    }

    public function sigil(string $sigil): array
    {
        return ['sigil' => $sigil];
    }
}
