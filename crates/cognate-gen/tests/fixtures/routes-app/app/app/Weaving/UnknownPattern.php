<?php

declare(strict_types=1);

namespace App\Weaving;

final class UnknownPattern extends WeavingFault
{
    public function __construct()
    {
        parent::__construct('No such pattern.', 'pattern_unknown', 404);
    }
}
