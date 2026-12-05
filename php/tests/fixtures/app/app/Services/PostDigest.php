<?php

namespace App\Services;

use App\Models\Post;

final class PostDigest
{
    /**
     * Lists every post with its author and comment count. The relations are
     * not eager loaded on purpose: this is the lazy-loading fixture.
     *
     * @return list<array{title: string, author: string, comments: int}>
     */
    public function build(): array
    {
        $rows = [];

        foreach (Post::query()->orderBy('id')->get() as $post) {
            $rows[] = [
                'title' => $post->title,
                'author' => $post->author->name,
                'comments' => $post->comments->count(),
            ];
        }

        return $rows;
    }
}
