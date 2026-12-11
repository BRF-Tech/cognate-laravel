<?php

namespace App\Http\Controllers;

use App\Models\Author;
use App\Models\Badge;
use App\Models\Banner;
use App\Models\Crest;
use App\Models\Post;
use App\Models\Ribbon;
use App\Models\Seal;
use App\Models\Stamp;

class KeyedController
{
    public function post(Post $post): array
    {
        return ['id' => $post->id, 'title' => $post->title];
    }

    public function draft(?Post $post = null): array
    {
        return ['title' => $post?->title];
    }

    public function byId(Post $post): array
    {
        return ['slug' => $post->slug];
    }

    public function badge(Badge $badge): array
    {
        return ['label' => $badge->label];
    }

    public function crest(Crest $crest): array
    {
        return ['label' => $crest->label];
    }

    public function ribbon(Ribbon $ribbon): array
    {
        return ['label' => $ribbon->label];
    }

    public function banner(Banner $banner): array
    {
        return ['label' => $banner->label];
    }

    public function seal(Seal $seal): array
    {
        return ['label' => $seal->label];
    }

    public function stamp(Stamp $stamp): array
    {
        return ['label' => $stamp->label];
    }

    public function token(string $token): array
    {
        return ['token' => $token];
    }

    public function note(string $note): array
    {
        return ['note' => $note];
    }

    public function authorPost(Author $author, Post $post): array
    {
        return ['author' => $author->name, 'title' => $post->title];
    }

    public function archived(Post $post): array
    {
        return ['title' => $post->title];
    }

    public function raw(Post $post): array
    {
        return ['exists' => $post->exists];
    }
}
