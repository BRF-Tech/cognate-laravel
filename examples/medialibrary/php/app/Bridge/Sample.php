<?php

namespace App\Bridge;

use DateTimeImmutable;

/**
 * Every kind of value the schema knows, for the round-trip test.
 */
final class Sample
{
    /**
     * @param  list<int>  $numbers
     * @param  array<string, string>  $labels
     * @param  list<Priority>  $history
     */
    public function __construct(
        public readonly string $title,
        public readonly Visibility $visibility,
        public readonly Priority $priority,
        public readonly array $numbers,
        public readonly array $labels,
        public readonly array $history,
        public readonly float $ratio,
        public readonly bool $pinned,
        public readonly ?DateTimeImmutable $publishedAt = null,
        public readonly ?string $note = null,
    ) {
    }
}
