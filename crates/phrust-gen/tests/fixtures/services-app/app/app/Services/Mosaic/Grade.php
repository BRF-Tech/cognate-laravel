<?php

declare(strict_types=1);

namespace App\Services\Mosaic;

enum Grade: string
{
    case Blank = 'blank';
    case Fair = 'fair';
    case Grand = 'grand';

    public static function forRatio(float $x): self
    {
        return match (true) {
            $x >= 5.0 => self::Grand,
            $x > 0.0 => self::Fair,
            default => self::Blank,
        };
    }

    public function label(): string
    {
        return ucfirst($this->value);
    }

    /** A grade's label by its name, or null when no grade has that name. */
    public static function labelOf(string $name): ?string
    {
        $grade = self::tryFrom($name);

        return $grade?->label();
    }

    /** Whether the named grade is a scoring one: an unknown name isn't. */
    public static function scoring(string $name): bool
    {
        $grade = self::tryFrom(strtolower($name));

        return $grade?->isScoring() ?? false;
    }

    /** Whether the name is the top grade's, compared without a variable in between. */
    public static function isTop(string $name): bool
    {
        return self::tryFrom($name) === self::Grand && self::tryFrom($name) !== self::Fair;
    }

    public function isScoring(): bool
    {
        return $this !== self::Blank;
    }
}
