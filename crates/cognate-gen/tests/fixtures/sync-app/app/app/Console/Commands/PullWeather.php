<?php

namespace App\Console\Commands;

use Illuminate\Console\Command;
use Illuminate\Http\Client\ConnectionException;
use Illuminate\Http\Client\Pool;
use Illuminate\Http\Client\RequestException;
use Illuminate\Support\Facades\Http;
use Throwable;

/**
 * Talks to the weather service: posts the readings as a form, asks for the forecast with a
 * query, and leans on the client's retries and timeout for the stations that misbehave.
 */
class PullWeather extends Command
{
    protected $signature = 'greenhouse:weather {endpoint : Base URL of the weather service}';

    protected $description = 'Send the greenhouse readings and fetch the forecast.';

    public function handle(): int
    {
        $base = $this->argument('endpoint');

        $posted = Http::asForm()->post($base.'/readings', [
            'station' => 'roof mast',
            'temps' => [18, 21.5],
            'flags' => ['frost' => false, 'wind' => true],
            'note' => null,
            'unit' => 'C/°',
        ]);
        $this->line('readings: '.$posted->status());

        $forecast = Http::acceptJson()->get($base.'/forecast?stale=1', ['days' => 3, 'place' => 'north & south', 'mark' => '~x']);
        $this->line('forecast: '.$forecast->status().' '.$forecast->body());

        $flaky = Http::retry(3, 20)->get($base.'/flaky');
        $this->line('flaky answered '.$flaky->status());

        $soft = Http::retry(2, 0, throw: false)->get($base.'/broken');
        $this->line('broken, not thrown: '.$soft->status());

        $this->line($this->insist($base));
        $this->line($this->onlyWhenUnreachable($base));

        $both = Http::pool(fn (Pool $pool) => [
            $pool->as('ahead')->get($base.'/forecast', ['days' => 1]),
            $pool->withToken('greenhouse-7')->get($base.'/broken'),
        ]);
        $this->line('pool: '.$both['ahead']->status().' and '.$both[0]->status());

        $this->line($this->impatiently($base));

        return self::SUCCESS;
    }

    /** Waits a little longer between the tries, then gives up with the last answer. */
    private function insist(string $base): string
    {
        try {
            Http::retry([15, 5])->post($base.'/broken', ['attempt' => 'loud']);
        } catch (RequestException $e) {
            return 'gave up: '.$e->getMessage();
        }

        return 'the broken station answered';
    }

    /** Retries only a connection that failed; a failed answer ends it at once. */
    private function onlyWhenUnreachable(string $base): string
    {
        try {
            Http::retry(4, 0, fn (Throwable $e) => $e instanceof ConnectionException)->get($base.'/broken');
        } catch (RequestException $e) {
            return 'not retried: '.$e->getMessage();
        }

        return 'retried';
    }

    private function impatiently(string $base): string
    {
        try {
            Http::timeout(1)->get($base.'/slow');
        } catch (ConnectionException $e) {
            return 'the slow station timed out';
        }

        return 'the slow station answered in time';
    }
}
