<?php

use App\Weaving\Knots\FlatKnot;
use App\Weaving\PatternBook;

return [
    'knots' => [
        'flat' => FlatKnot::class,
        'reef' => '\App\Weaving\Knots\ReefKnot',
        'book' => PatternBook::class,
        'gone' => 'App\Weaving\Knots\GoneKnot',
        'none' => '',
    ],
];
