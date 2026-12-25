<?php

declare(strict_types=1);

namespace App\Weaving;

final class EmptyBobbin extends WeavingFault
{
    public function __construct()
    {
        parent::__construct('No thread is left.', 'bobbin_empty', 409);
    }
}
