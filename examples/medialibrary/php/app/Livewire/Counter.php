<?php

namespace App\Livewire;

use Livewire\Component;

/**
 * A Livewire component, for the `http_forward` example: its page, its script and its update
 * requests (session, CSRF token, snapshot checksum) all go through the Rust app to PHP.
 */
class Counter extends Component
{
    public int $count = 0;

    public function increment(): void
    {
        $this->count++;
    }

    public function render()
    {
        return view('livewire.counter');
    }
}
