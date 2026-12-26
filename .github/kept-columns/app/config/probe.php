<?php

return [
    'present' => 'set',
    'nothing' => null,
    'list' => ['first', 'second'],
    'branch' => ['leaf' => 'deep'],
    'computed' => strtoupper('made'),
    'named' => env(default: 'fallback', key: 'KEPT_NOT_SET'),
    'unset' => env('KEPT_NOT_SET', 'fallback'),
];
