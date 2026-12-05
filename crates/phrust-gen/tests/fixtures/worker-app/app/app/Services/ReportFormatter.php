<?php

namespace App\Services;

/** Plain formatting: translated over PHP's values (`php_rt`). */
final class ReportFormatter
{
    public function line(string $label, int $count): string
    {
        return sprintf('%s: %d', $label, $count);
    }
}
