<?php

declare(strict_types=1);

namespace App\Services\Handles;

interface Sound
{
    public function heard(): string;
}
