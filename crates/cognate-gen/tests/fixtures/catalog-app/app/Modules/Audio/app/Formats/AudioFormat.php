<?php

namespace Modules\Audio\Formats;

use App\Formats\Contracts\LendingFormat;

/** The audio format this module lends in. */
final class AudioFormat implements LendingFormat
{
    private const CODEC = 'opus';

    public function key(): string
    {
        return 'audio';
    }

    public function label(): string
    {
        return 'Audio ('.self::CODEC.')';
    }

    public function revision(): string
    {
        return '1.4.2';
    }

    public function reader(): string
    {
        return 'reader-'.$this->key();
    }
}
