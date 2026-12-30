<?php

namespace Tests;

use Composer\InstalledVersions;

/**
 * Whether the installed Symfony is one that answers as its patch releases of December 2026 do:
 * 7.4.28, 8.1.16, 8.2.3 and later in those branches (8.0 has none). The generators have the same
 * ranges (crates/cognate-gen/src/symfony_rules.rs), and the tables have both answers.
 */
final class SymfonyReleases
{
    /** The page of symfony/error-handler has a viewport line. */
    public static function errorPageHasViewport(): bool
    {
        return self::since('symfony/error-handler');
    }

    /** symfony/http-foundation gives an attachment for an old Internet Explorer "private". */
    public static function attachmentStaysPrivate(): bool
    {
        return self::since('symfony/http-foundation');
    }

    private static function since(string $package): bool
    {
        $version = ltrim((string) InstalledVersions::getPrettyVersion($package), 'v');
        $in = static fn (string $from, string $to): bool => version_compare($version, $from, '>=') && version_compare($version, $to, '<');

        return $in('7.4.28', '8.0.0') || $in('8.1.16', '8.2.0') || version_compare($version, '8.2.3', '>=');
    }
}
