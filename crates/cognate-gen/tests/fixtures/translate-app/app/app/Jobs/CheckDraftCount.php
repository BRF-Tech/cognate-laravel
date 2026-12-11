<?php

namespace App\Jobs;

use App\Models\Post;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;
use Illuminate\Queue\Attributes\Tries;

/** Laravel 13's `#[Tries]` sets how many times the worker runs it, as `$tries` does. */
#[Tries(5)]
class CheckDraftCount implements ShouldQueue
{
    use Queueable;

    public function __construct(public int $minimum) {}

    public function handle(): void
    {
        $count = Post::query()->where('published', false)->count();
        if ($count >= $this->minimum) {
            return;
        }
    }
}
