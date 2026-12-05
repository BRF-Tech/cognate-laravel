<?php

return [
    // The directory the Rust app writes uploads to before it calls media.add.
    'inbox' => env('MEDIA_EXAMPLE_INBOX', storage_path('app/inbox')),
];
