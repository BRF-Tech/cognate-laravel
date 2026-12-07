<?php

use App\Shipping\Rounders\CeilRounder;
use App\Shipping\Rounders\ExactRounder;

return [
    'rounding' => [
        'metro' => CeilRounder::class,
        'rural' => ExactRounder::class,
    ],
];
