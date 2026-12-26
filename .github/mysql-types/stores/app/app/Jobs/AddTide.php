<?php

namespace App\Jobs;

use App\Models\Tide;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;
use RuntimeException;

/** Writes how often it ran; `rough` fails each time. */
class AddTide implements ShouldQueue
{
    use Queueable;

    public int $tries = 2;

    public function __construct(public string $spot) {}

    public function handle(): void
    {
        Tide::create(['spot' => $this->spot, 'level' => $this->attempts()]);
        if ($this->spot === 'rough') {
            throw new RuntimeException('Too rough.');
        }
    }
}
