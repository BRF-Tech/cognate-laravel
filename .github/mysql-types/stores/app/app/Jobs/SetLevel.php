<?php

namespace App\Jobs;

use App\Models\Tide;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;

class SetLevel implements ShouldQueue
{
    use Queueable;

    public function __construct(public string $spot, public int $level) {}

    public function handle(): void
    {
        Tide::where('spot', $this->spot)->update(['level' => $this->level]);
    }
}
