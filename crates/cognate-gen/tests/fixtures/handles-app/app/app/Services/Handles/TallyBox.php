<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class TallyBox
{
    public function __construct(public readonly Tally $inner) {}
}
