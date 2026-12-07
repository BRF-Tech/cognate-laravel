<?php

declare(strict_types=1);

namespace Cognate\Audit\Facts;

use RuntimeException;

/**
 * Runs child processes with an argv array (no shell), a working directory, an
 * environment and an optional timeout. Output goes to temporary files, so a chatty
 * child can't block on a full pipe.
 */
final class Shell
{
    public function __construct(private readonly string $tempDir) {}

    /**
     * @param list<string> $command
     * @param array<string, string>|null $env
     * @return array{exit: int, stdout: string, stderr: string, timed_out: bool, seconds: float}
     */
    public function run(array $command, string $cwd, ?array $env = null, ?int $timeout = null): array
    {
        return $this->runMany([[$command, $cwd, $env, $timeout]], 1)[0];
    }

    /**
     * Runs the jobs with at most $concurrency at a time. Results keep the job order.
     *
     * @param list<array{0: list<string>, 1: string, 2: array<string, string>|null, 3: int|null}> $jobs
     * @return list<array{exit: int, stdout: string, stderr: string, timed_out: bool, seconds: float}>
     */
    public function runMany(array $jobs, int $concurrency): array
    {
        $results = [];
        $running = [];
        $next = 0;
        $concurrency = max(1, $concurrency);

        while ($next < count($jobs) || $running !== []) {
            while ($next < count($jobs) && count($running) < $concurrency) {
                $running[$next] = $this->start($jobs[$next]);
                $next++;
            }

            foreach ($running as $index => $process) {
                $status = proc_get_status($process['handle']);
                $elapsed = microtime(true) - $process['started'];
                if ($status['running']) {
                    if ($process['timeout'] !== null && $elapsed > $process['timeout']) {
                        proc_terminate($process['handle'], 9);
                        $running[$index]['timed_out'] = true;
                    }

                    continue;
                }

                $exit = $status['exitcode'];
                proc_close($process['handle']);
                $results[$index] = [
                    'exit' => $running[$index]['timed_out'] ? 124 : $exit,
                    'stdout' => (string) file_get_contents($process['out']),
                    'stderr' => (string) file_get_contents($process['err']),
                    'timed_out' => $running[$index]['timed_out'],
                    'seconds' => round($elapsed, 2),
                ];
                @unlink($process['out']);
                @unlink($process['err']);
                unset($running[$index]);
            }

            if ($running !== []) {
                usleep(50_000);
            }
        }

        ksort($results);

        return array_values($results);
    }

    /**
     * @param array{0: list<string>, 1: string, 2: array<string, string>|null, 3: int|null} $job
     * @return array{handle: resource, out: string, err: string, started: float, timeout: int|null, timed_out: bool}
     */
    private function start(array $job): array
    {
        [$command, $cwd, $env, $timeout] = $job;
        if (! is_dir($this->tempDir) && ! @mkdir($this->tempDir, 0777, true) && ! is_dir($this->tempDir)) {
            throw new RuntimeException('Cannot create '.$this->tempDir);
        }
        $out = tempnam($this->tempDir, 'out');
        $err = tempnam($this->tempDir, 'err');
        if ($out === false || $err === false) {
            throw new RuntimeException('Cannot create temporary files in '.$this->tempDir);
        }

        $descriptors = [
            0 => ['file', DIRECTORY_SEPARATOR === '\\' ? 'NUL' : '/dev/null', 'r'],
            1 => ['file', $out, 'w'],
            2 => ['file', $err, 'w'],
        ];
        $handle = proc_open($command, $descriptors, $pipes, $cwd, $env);
        if (! is_resource($handle)) {
            throw new RuntimeException('Cannot start: '.implode(' ', $command));
        }

        return ['handle' => $handle, 'out' => $out, 'err' => $err, 'started' => microtime(true), 'timeout' => $timeout, 'timed_out' => false];
    }

    /**
     * The last lines of a process's output, for error messages. Blank lines, the padding of
     * Symfony Console's error boxes and the command synopsis Composer prints after an error
     * (`install [--prefer-source] ...`) are left out.
     */
    public static function tail(string $text, int $lines = 15): string
    {
        $text = preg_replace('/\e\[[0-9;?]*[A-Za-z]|\e\][^\a]*\a/', '', $text) ?? $text;
        $kept = [];
        foreach (preg_split('/\R/', $text) ?: [] as $line) {
            $line = trim($line);
            if ($line === '' || preg_match('/^[a-z][a-z:-]* \[--/', $line) === 1) {
                continue;
            }
            // Collision (Laravel's console error renderer) prints the exception, then
            // `at <file>:<line>` and a source excerpt: keep the exception and where it was thrown.
            if (preg_match('/^at \S+:\d+$/', $line) === 1) {
                $kept[] = $line;

                return implode("\n", array_slice($kept, -$lines));
            }
            $kept[] = $line;
        }

        return implode("\n", array_slice($kept, -$lines));
    }
}
