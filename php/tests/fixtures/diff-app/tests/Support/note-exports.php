<?php

// The defaults NoteExportsServiceProvider merges under `note_exports`.
return [
    'format' => 'csv',
    'columns' => ['title', 'updated_at'],
    'zip' => false,
];
