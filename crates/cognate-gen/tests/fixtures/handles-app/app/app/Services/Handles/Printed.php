<?php

declare(strict_types=1);

namespace App\Services\Handles;

interface Printed
{
    public function label(): string;
}
