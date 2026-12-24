<?php

namespace App\Http\Controllers;

class StopController
{
    public function stop(string $why): string
    {
        if ($why === 'refused') {
            abort(403);
        }
        if ($why === 'refused-why') {
            abort(403, 'Not "yours" & <b>theirs</b>');
        }
        if ($why === 'gone') {
            abort(404, 'It was here');
        }
        if ($why === 'stale') {
            abort(419);
        }
        if ($why === 'broken') {
            abort(500, 'What the log keeps');
        }

        return 'open';
    }

    public function store(): string
    {
        return 'stored';
    }
}
