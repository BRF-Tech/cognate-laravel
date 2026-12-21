<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class Crate
{
    public function __construct(public readonly Counter $inner) {}
}
