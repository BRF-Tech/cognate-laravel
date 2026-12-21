<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class Point
{
    public function __construct(public readonly int $x) {}
}
