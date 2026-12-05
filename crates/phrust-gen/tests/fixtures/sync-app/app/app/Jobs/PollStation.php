<?php

declare(strict_types=1);

namespace App\Jobs;

use App\Models\JournalEntry;
use App\Models\Station;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;
use RuntimeException;
use Throwable;

/**
 * Asks a weather station for a reading. A station that isn't calibrated throws; after two
 * thrown runs the job gives up and the journal says why.
 */
class PollStation implements ShouldQueue
{
    use Queueable;

    private const PAUSE = 2;

    public int $tries = 4;

    public int $maxExceptions = 2;

    public int $timeout = 25;

    public function __construct(public string $slug) {}

    /** Seconds before each retry. */
    public function backoff(): array
    {
        return [self::PAUSE, self::PAUSE * 3 - 1];
    }

    public function middleware(): array
    {
        return [];
    }

    public function handle(): void
    {
        JournalEntry::create(['topic' => 'poll.run', 'subject' => $this->slug.' #'.$this->attempts()]);
        $station = Station::query()->where('slug', $this->slug)->first();
        if ($station === null || ! $station->calibrated) {
            throw new RuntimeException("{$this->slug} needs calibration first");
        }
        JournalEntry::create(['topic' => 'poll.read', 'subject' => $station->label]);
    }

    public function failed(Throwable $e): void
    {
        JournalEntry::create(['topic' => 'poll.gave_up', 'subject' => $this->slug.': '.$e->getMessage()]);
    }
}
