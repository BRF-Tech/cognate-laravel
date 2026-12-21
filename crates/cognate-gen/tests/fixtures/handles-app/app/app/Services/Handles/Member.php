<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class Member
{
    private int $n = 0;
    public function __construct(Club $club)
    {
        $club->setHead($this);
    }
    public function call(): int
    {
        $this->n = $this->n + 1;
        return $this->n;
    }
    public function calls(): int
    {
        return $this->n;
    }
}
