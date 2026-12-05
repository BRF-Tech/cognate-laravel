<?php

namespace App\Listeners;

use App\Events\PostPublished;

class NotifyFollowers
{
    public function handle(PostPublished $event): void
    {
        foreach ($event->post->author->posts as $post) {
            logger()->info($post->title);
        }
    }
}
