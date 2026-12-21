<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class SubBox
{
    public function __construct(public readonly SubCounter $s) {}
}
