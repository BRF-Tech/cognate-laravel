<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class Outer
{
    public function __construct(public readonly Crate $crate) {}
}
