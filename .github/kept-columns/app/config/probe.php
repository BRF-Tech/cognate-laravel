<?php

return [
    'present' => 'set',
    'nothing' => null,
    'empty' => '',
    'missing' => env('KEPT_NOT_SET'),
    'list' => ['first', 'second'],
    'branch' => ['leaf' => 'deep', 'early' => ['z' => 1, 'b' => 2]],
    'computed' => strtoupper('made'),
    'named' => env(default: 'fallback', key: 'KEPT_NOT_SET'),
    'unset' => env('KEPT_NOT_SET', 'fallback'),
];
