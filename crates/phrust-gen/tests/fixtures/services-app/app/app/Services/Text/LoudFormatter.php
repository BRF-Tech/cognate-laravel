<?php

declare(strict_types=1);

namespace App\Services\Text;

/** Shouts: the base format, upper-cased, with its text starred inside the brackets. */
final class LoudFormatter extends Formatter
{
    public function format(string $word): string
    {
        return strtoupper(parent::format($word)).'!';
    }

    public function describe(): string
    {
        return 'loud, '.parent::describe();
    }

    protected function wrap(string $text): string
    {
        return parent::wrap('*'.$text.'*');
    }
}
