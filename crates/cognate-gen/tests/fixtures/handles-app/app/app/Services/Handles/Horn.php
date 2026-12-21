<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class Horn implements LoudSound
{
    public function heard(): string
    {
        return 'horn';
    }
}
