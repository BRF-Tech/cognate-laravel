<?php

namespace App\Livewire;

use Livewire\Component;

class Counter extends Component
{
    public int $count = 0;

    public function increment(): void
    {
        $this->validate(['count' => 'integer|max:10']);
        $this->count++;
    }
}
