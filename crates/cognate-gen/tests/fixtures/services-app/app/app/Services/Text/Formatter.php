<?php

declare(strict_types=1);

namespace App\Services\Text;

/** Wraps a word in brackets; subclasses change the brackets or the word. */
class Formatter
{
    public function __construct(
        protected string $open = '[',
        protected string $close = ']',
    ) {}

    public function format(string $word): string
    {
        return $this->wrap(trim($word));
    }

    public function describe(): string
    {
        return 'brackets '.$this->open.$this->close;
    }

    protected function wrap(string $text): string
    {
        return $this->open.$text.$this->close;
    }
}
