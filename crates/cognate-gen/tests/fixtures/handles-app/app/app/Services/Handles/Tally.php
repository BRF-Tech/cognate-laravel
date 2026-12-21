<?php

declare(strict_types=1);

namespace App\Services\Handles;

interface Tally
{
    public function bump(): int;
    public function count(): int;
}
