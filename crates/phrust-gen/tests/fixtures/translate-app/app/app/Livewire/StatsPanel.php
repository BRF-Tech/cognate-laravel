<?php

declare(strict_types=1);

namespace App\Livewire;

use App\Services\Reports\Label;
use App\Services\Reports\Tally;
use Illuminate\Support\Collection;
use Livewire\Component;

/** A Livewire component: package code the bridge forwards to PHP (`http_forward`). */
class StatsPanel extends Component
{
    public string $title = '';

    public function mount(Tally $tally): void
    {
        $this->title = Label::of('posts').': '.$tally->total(new Collection([1, 2, 3]));
    }

    public function render(): string
    {
        return '<div>{{ $title }}</div>';
    }
}
