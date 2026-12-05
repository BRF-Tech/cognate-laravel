<?php

namespace App\Listeners;

use App\Events\PostPublished;

class QueuePostDigest
{
    public function handle(PostPublished $event): void
    {
        logger()->info('Post '.$event->postId.' published');
    }
}
