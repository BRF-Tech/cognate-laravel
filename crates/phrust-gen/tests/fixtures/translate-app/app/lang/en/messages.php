<?php

return [
    'welcome' => 'Welcome, :name!',
    'shout' => 'HELLO :NAME, :Name and :name',
    'apples' => '{0} No apples|[1,19] Some apples|[20,*] Many apples',
    'items' => 'One item|:count items',
    'minutes' => '{1} A minute ago|[2,*] :count minutes ago',
    'nested' => [
        'title' => 'Nested title',
        'deeper' => ['line' => 'Deep :what'],
        'list' => ['first', 'second'],
    ],
    'dotted.key' => 'A key with a dot',
    'zero' => '0',
    'number' => 5,
    'flag' => true,
    'empty' => '',
    'empty_group' => [],
    'only_en' => 'Only in English',
    'multi' => "Line one\nLine two",
    'quote' => 'It\'s <b>"bold"</b> & more',
    'joined' => 'Joined ' . 'text',
];
