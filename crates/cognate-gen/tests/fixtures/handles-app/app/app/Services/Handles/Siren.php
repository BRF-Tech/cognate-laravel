<?php

declare(strict_types=1);

namespace App\Services\Handles;

enum Siren: string implements Sound
{
    case Loud = 'loud';
    public function heard(): string
    {
        return 'siren';
    }
}
