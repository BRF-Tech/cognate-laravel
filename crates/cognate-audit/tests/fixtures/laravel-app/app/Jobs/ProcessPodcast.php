<?php

namespace App\Jobs;

use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;

class ProcessPodcast implements ShouldQueue
{
    use Queueable;

    public function __construct(public int $podcastId)
    {
    }

    public function handle(): void
    {
        logger()->info('processing', ['podcast' => $this->podcastId]);
    }
}
