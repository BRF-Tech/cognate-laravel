<?php

namespace Modules\Braille\Formats;

use App\Formats\Contracts\LendingFormat;

/** The braille format this module lends in. */
final class BrailleFormat implements LendingFormat
{
    public function key(): string
    {
        return 'braille';
    }

    public function label(): string
    {
        return 'Braille';
    }

    public function revision(): string
    {
        return '0.9.0';
    }

    public function reader(): string
    {
        return 'reader-tactile';
    }
}
