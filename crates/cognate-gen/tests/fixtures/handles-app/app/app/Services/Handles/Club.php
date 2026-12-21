<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class Club
{
    private ?Member $head = null;
    private array $members = [];
    public function setHead(Member $m): void
    {
        $this->head = $m;
    }
    public function add(Member $m): void
    {
        $this->members[] = $m;
    }
    public function headCalls(): int
    {
        return $this->head?->calls() ?? -1;
    }
    public function firstCalls(): int
    {
        return $this->callsOf($this->members[0]);
    }
    private function callsOf(Member $m): int
    {
        return $m->calls();
    }
}
