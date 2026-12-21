<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class Made
{
    public Counter $c;
    public function __construct()
    {
        $this->c = new Counter;
    }
}
