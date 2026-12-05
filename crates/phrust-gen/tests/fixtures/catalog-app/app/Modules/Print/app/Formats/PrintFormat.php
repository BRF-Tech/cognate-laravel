<?php

namespace Modules\Print\Formats;

use App\Formats\Contracts\LendingFormat;

/** The print format this module lends in. */
final class PrintFormat implements LendingFormat
{
    public function key(): string
    {
        return 'print';
    }

    public function label(): string
    {
        return 'Print';
    }

    public function revision(): string
    {
        return '2.1.0';
    }

    public function reader(): string
    {
        return 'reader-print';
    }
}
