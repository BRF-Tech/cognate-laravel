<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class Bag
{
    private array $items = [];
    public function add(Counter $c): void
    {
        $this->items[] = $c;
    }
    public function first(): Counter
    {
        return $this->items[0];
    }
}
