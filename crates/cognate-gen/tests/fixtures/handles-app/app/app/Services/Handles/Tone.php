<?php

declare(strict_types=1);

namespace App\Services\Handles;

enum Tone: string
{
    case Low = 'low';
    case High = 'high';
}
