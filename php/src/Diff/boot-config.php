<?php

declare(strict_types=1);

/*
 * Run by the recorder (RecordRequests::deferredConfig) in a separate PHP process, in a
 * cognate-diff work copy of the app: boots a fresh application of the app as Laravel's tests boot
 * it, and prints the config leaves its deferred providers add, as one line
 * `COGNATE-BOOT-CONFIG <json>`: {"deferred": {"dot.key": value, ...}, "failed": ["Provider:
 * reason", ...]}.
 *
 * A test's application is bootstrapped through the console kernel (`CreatesApplication`), whose
 * bootstrap() runs the bootstrappers (the providers boot, the `booted` callbacks run: where the
 * recorder takes its baseline) and then loads every deferred provider (`loadDeferredProviders()`).
 * What those merge, `laravel/tinker`'s config for one, arrives after the baseline and is no
 * change the test made, so the recorder takes it into its baseline from here. The leaves are read
 * after the BootProviders bootstrapper (as the test app's baseline) and again once the console
 * kernel loaded the deferred providers, and then each deferred service still not loaded; the
 * difference is printed. Doing this here, and not in the app under test, keeps what the test runs,
 * and so what is recorded, as it is.
 *
 * Argument: the app's base path. Values that aren't plain data (objects, closures) are left out.
 */

$base = $argv[1] ?? getcwd();
require $base.'/vendor/autoload.php';

$plain = static function (mixed $value) use (&$plain): bool {
    if (is_array($value)) {
        foreach ($value as $item) {
            if (! $plain($item)) {
                return false;
            }
        }

        return true;
    }
    if (is_float($value)) {
        return is_finite($value);
    }

    return $value === null || is_scalar($value);
};

$app = require $base.'/bootstrap/app.php';
$before = null;
$app->afterBootstrapping(Illuminate\Foundation\Bootstrap\BootProviders::class, static function ($app) use (&$before): void {
    $before = Cognate\Diff\RecordRequests::configLeaves((array) $app['config']->all());
});
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
if (! is_array($before)) {
    fwrite(STDERR, "the BootProviders bootstrapper never ran\n");
    exit(1);
}

// What the console kernel didn't load, one service at a time: a provider that fails to load here
// adds nothing, and the others still load.
$failed = [];
foreach ($app->getDeferredServices() as $service => $provider) {
    try {
        $app->loadDeferredProvider($service);
    } catch (Throwable $e) {
        $failed[$provider] = $provider.': '.$e::class.': '.mb_strimwidth((string) strtok($e->getMessage(), "\n"), 0, 200, '...');
    }
}
$failed = array_values($failed);

$deferred = [];
foreach (Cognate\Diff\RecordRequests::configLeaves((array) $app['config']->all()) as $key => $value) {
    if (! array_key_exists($key, $before) && $plain($value)) {
        $deferred[$key] = $value;
    }
}
ksort($deferred);

echo "\n", 'COGNATE-BOOT-CONFIG ', json_encode(['deferred' => $deferred === [] ? new stdClass() : $deferred, 'failed' => $failed], JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_INVALID_UTF8_SUBSTITUTE | JSON_PRESERVE_ZERO_FRACTION), "\n";
