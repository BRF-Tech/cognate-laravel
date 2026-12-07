<?php

declare(strict_types=1);

namespace Cognate\Diff\PhpUnit;

use Cognate\Diff\RecordRequests;
use Cognate\Diff\TestContext;
use PHPUnit\Event\Code\Test;
use PHPUnit\Event\Test\Errored;
use PHPUnit\Event\Test\ErroredSubscriber;
use PHPUnit\Event\Test\Failed;
use PHPUnit\Event\Test\FailedSubscriber;
use PHPUnit\Event\Test\Finished;
use PHPUnit\Event\Test\FinishedSubscriber;
use PHPUnit\Event\Test\MarkedIncomplete;
use PHPUnit\Event\Test\MarkedIncompleteSubscriber;
use PHPUnit\Event\Test\Passed;
use PHPUnit\Event\Test\PassedSubscriber;
use PHPUnit\Event\Test\Prepared;
use PHPUnit\Event\Test\PreparedSubscriber;
use PHPUnit\Event\Test\Skipped;
use PHPUnit\Event\Test\SkippedSubscriber;
use PHPUnit\Runner\Extension\Extension;
use PHPUnit\Runner\Extension\Facade;
use PHPUnit\Runner\Extension\ParameterCollection;
use PHPUnit\TextUI\Configuration\Configuration;

/**
 * PHPUnit (10+, so Pest too) extension that tells the recorder which test is running and
 * writes one `{"type": "test"}` line per finished test with its outcome and request count.
 *
 * `cognate-diff record` adds it to the phpunit.xml of the work copy only. It does nothing
 * unless COGNATE_DIFF_RECORD is set.
 */
final class RecordingExtension implements Extension
{
    public function bootstrap(Configuration $configuration, Facade $facade, ParameterCollection $parameters): void
    {
        if (RecordRequests::directoryFromEnvironment() === null) {
            return;
        }

        $facade->registerSubscribers(
            new class implements PreparedSubscriber {
                public function notify(Prepared $event): void
                {
                    TestContext::start(RecordingExtension::id($event->test()), $event->test()->file());
                }
            },
            new class implements PassedSubscriber {
                public function notify(Passed $event): void
                {
                    TestContext::$status = 'passed';
                }
            },
            new class implements FailedSubscriber {
                public function notify(Failed $event): void
                {
                    TestContext::$status = 'failed';
                    TestContext::$failure = RecordingExtension::failure($event->throwable());
                }
            },
            new class implements ErroredSubscriber {
                public function notify(Errored $event): void
                {
                    TestContext::$status = 'errored';
                    TestContext::$failure = RecordingExtension::failure($event->throwable());
                }
            },
            new class implements SkippedSubscriber {
                public function notify(Skipped $event): void
                {
                    TestContext::$status = 'skipped';
                }
            },
            new class implements MarkedIncompleteSubscriber {
                public function notify(MarkedIncomplete $event): void
                {
                    TestContext::$status = 'incomplete';
                }
            },
            new class implements FinishedSubscriber {
                public function notify(Finished $event): void
                {
                    $dir = RecordRequests::directoryFromEnvironment();
                    if ($dir !== null && is_dir($dir)) {
                        $line = [
                            'type' => 'test',
                            'test' => RecordingExtension::id($event->test()),
                            'test_file' => $event->test()->file(),
                            'status' => TestContext::$status,
                            'requests' => TestContext::$requests,
                        ];
                        if (TestContext::$failure !== null) {
                            $line['failure'] = TestContext::$failure;
                        }
                        RecordRequests::append($dir, $line);
                    }
                    TestContext::$test = null;
                    TestContext::$file = null;
                    TestContext::$failure = null;
                    TestContext::$requests = 0;
                }
            },
        );
    }

    /**
     * A failed or errored test's throwable, as the test line records it.
     *
     * @return array{class: string, message: string}
     */
    public static function failure(\PHPUnit\Event\Code\Throwable $throwable): array
    {
        return ['class' => $throwable->className(), 'message' => substr($throwable->message(), 0, 4000)];
    }

    /**
     * `Class::method`, plus `#<data set>` for a test with data, as PHPUnit names the test.
     */
    public static function id(Test $test): string
    {
        return $test->id();
    }
}
