<?php

namespace App\Jobs;

use App\Models\Post;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;

class CheckPostCount implements ShouldQueue
{
    use Queueable;

    public int $tries = 3;

    public function __construct(public int $minimum, public string $label) {}

    public function handle(): void
    {
        $count = Post::query()->where('published', true)->count();
        if ($count >= $this->minimum) {
            return;
        }
        $first = Post::query()->orderBy('id')->first();
    }
}
