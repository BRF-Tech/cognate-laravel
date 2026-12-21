<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class Card implements Printed
{
    public function label(): string
    {
        return 'card';
    }
}
