<?php

namespace Tests\Feature;

use Composer\InstalledVersions;
use Illuminate\Database\Eloquent\Attributes\ScopedBy;
use ReflectionAttribute;
use ReflectionClass;
use Tests\TestCase;

/**
 * The shared table of package classes a model's parents and traits reach
 * (php/tests/fixtures/model-classes.json), checked against the classes installed on each Laravel
 * major the bridge workflow runs. Both generators keep a model in PHP when its chain reaches a
 * class the table says adds a global scope, or one it has no row for, or one installed outside
 * the row's versions. So each row must still hold on the installed version: its direct traits are
 * exactly `class_uses()`, each of them has a row of its own, a scope-free row adds no global scope
 * and carries no `#[ScopedBy]` (a framework trait boots and initializes nothing either), a row
 * that adds a scope still adds it, and Eloquent's `HasGlobalScopes` reads `#[ScopedBy]` the way
 * one of the measured versions does. A release that adds a scope, a hook or a trait fails here
 * instead of passing silently.
 */
class ModelClassesTest extends TestCase
{
    private const TABLE = __DIR__.'/../../../../../php/tests/fixtures/model-classes.json';

    public function test_each_row_holds_for_the_installed_class(): void
    {
        $table = json_decode((string) file_get_contents(self::TABLE), true);
        $rows = array_column($table['rows'], null, 'class');
        $laravel = self::installed('laravel/framework');
        $this->assertTrue(self::inRange($table['supported_laravel'], $laravel), "Laravel $laravel is outside the supported range");
        fwrite(STDERR, "model-classes: laravel/framework $laravel\n");

        $checked = 0;
        foreach ($table['rows'] as $row) {
            $class = $row['class'];
            if ($row['scope'] === 'deny-only') {
                continue;
            }
            if (! class_exists($class) && ! trait_exists($class)) {
                // This gates the installs the bridge workflow makes: the latest Laravel 12.x on
                // PHP 8.3 and the 13.x the example's lock pins on PHP 8.4. A row whose class is newer
                // than Laravel 12.0 (`TransformsToResource`) carries no `since` version yet, so an
                // early 12.x install fails here.
                $this->assertNotSame('laravel/framework', $row['package'], "$class isn't installed");

                continue;
            }
            $range = $row['range'] === 'supported' ? $table['supported_laravel'] : $row['range'];
            $version = self::installed($row['package']);
            $this->assertTrue(self::inRange($range, $version), "$class: {$row['package']} $version is outside $range");

            $uses = array_values(class_uses($class));
            $listed = array_values(array_filter($row['traits'], 'trait_exists'));
            sort($uses);
            sort($listed);
            $this->assertSame($listed, $uses, "$class: its direct traits");
            foreach ($uses as $trait) {
                $this->assertArrayHasKey($trait, $rows, "$trait, used by $class, has no row");
            }

            $r = new ReflectionClass($class);
            $text = (string) file_get_contents((string) $r->getFileName());
            if ($row['role'] === 'machinery') {
                foreach ($row['bodies'] as $method => $variants) {
                    $this->assertContains(self::body($r, $method), $variants, "$class::$method isn't a measured variant");
                }
            } elseif ($row['scope'] === 'free') {
                $this->assertStringNotContainsString('addGlobalScope', $text, "$class adds a global scope");
                $this->assertSame([], $r->getAttributes(ScopedBy::class, ReflectionAttribute::IS_INSTANCEOF), "$class carries #[ScopedBy]");
                if ($row['package'] === 'laravel/framework' && $row['role'] === 'trait') {
                    $own = array_map(fn ($m) => $m->getName(), $r->getMethods());
                    $this->assertNotContains('boot'.$r->getShortName(), $own, "$class boots");
                    $this->assertNotContains('initialize'.$r->getShortName(), $own, "$class initializes");
                }
            } else {
                $this->assertStringContainsString('addGlobalScope(new '.class_basename($row['scope']), $text, "$class no longer adds {$row['scope']}");
            }
            $checked++;
        }
        $this->assertGreaterThan(0, $checked);
    }

    /** The installed version of a package, without a leading `v`. */
    private static function installed(string $package): string
    {
        return ltrim((string) InstalledVersions::getPrettyVersion($package), 'v');
    }

    /** Whether `$version` is inside a range of the table (`>=a <b`, `>=a <=b`). */
    private static function inRange(string $range, string $version): bool
    {
        foreach (explode(' ', $range) as $bound) {
            preg_match('/^(>=|<=|<|>)(.+)$/', $bound, $m);
            if (! $m || ! version_compare($version, $m[2], $m[1])) {
                return false;
            }
        }

        return true;
    }

    /**
     * A method's source as the table records it: its lines, `//` comments removed, every run of
     * spaces and newlines one space.
     */
    private static function body(ReflectionClass $r, string $method): string
    {
        $m = $r->getMethod($method);
        $lines = array_slice(file((string) $r->getFileName()), $m->getStartLine() - 1, $m->getEndLine() - $m->getStartLine() + 1);
        $text = (string) preg_replace('#//.*$#m', '', implode('', $lines));

        return trim((string) preg_replace('/[ \n]+/', ' ', $text));
    }
}
