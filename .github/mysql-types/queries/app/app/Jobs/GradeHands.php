<?php

namespace App\Jobs;

use App\Models\Hand;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;

class GradeHands implements ShouldQueue
{
    use Queueable;

    public function __construct(public string $name, public int $grade) {}

    public function handle(): void
    {
        Hand::where('name', $this->name)->update(['grade' => $this->grade]);
    }
}
