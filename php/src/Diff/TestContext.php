<?php

declare(strict_types=1);

namespace Cognate\Diff;

/**
 * The test that is running, as PHPUnit's events report it (see PhpUnit\RecordingExtension).
 * RecordRequests stamps every recorded request with it.
 */
final class TestContext
{
    public static ?string $test = null;

    public static ?string $file = null;

    public static string $status = 'unknown';

    /**
     * Why the running test failed or errored, as PHPUnit reports it: the throwable's class and
     * message (cut to 4000 bytes). Recorded on the test's line as `failure`.
     *
     * @var array{class: string, message: string}|null
     */
    public static ?array $failure = null;

    /** Requests recorded in the running test so far. */
    public static int $requests = 0;

    /**
     * Where the running request comes from when it isn't a feature test: `smoke` for the GETs
     * `cognate-diff record --smoke` sends (smoke.php). Recorded as the request's `source`.
     */
    public static ?string $source = null;

    public static function start(string $test, ?string $file): void
    {
        self::$test = $test;
        self::$file = $file;
        self::$status = 'unknown';
        self::$failure = null;
        self::$requests = 0;
    }

    /**
     * The running test: from the extension when it is loaded, otherwise the nearest PHPUnit
     * test case on the call stack (`Class::method`).
     */
    public static function current(): ?string
    {
        if (self::$test !== null) {
            return self::$test;
        }
        foreach (debug_backtrace(DEBUG_BACKTRACE_PROVIDE_OBJECT | DEBUG_BACKTRACE_IGNORE_ARGS) as $frame) {
            $object = $frame['object'] ?? null;
            if ($object instanceof \PHPUnit\Framework\TestCase) {
                $name = method_exists($object, 'nameWithDataSet') ? $object->nameWithDataSet() : (method_exists($object, 'getName') ? $object->getName() : '?');

                return $object::class.'::'.$name;
            }
        }

        return null;
    }
}
