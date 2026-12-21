<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class TraitBox
{
    public function __construct(public readonly Traited $t) {}
}
