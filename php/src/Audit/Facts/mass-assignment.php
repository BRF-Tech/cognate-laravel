<?php

declare(strict_types=1);

/*
 * Runs in the app's directory (the work copy): boots the app the way `artisan` does and prints,
 * as JSON, the switches Eloquent holds for every model: whether the guards are off
 * (`Model::unguard()`), whether a key a model doesn't fill throws instead of being dropped
 * (`Model::preventSilentlyDiscardingAttributes()`, `Model::shouldBeStrict()`), and whether a
 * model's JSON has its relations in snake case (`Model::$snakeAttributes`). What the app turns on
 * or off later, for one request, isn't here: the generator reads its source for it.
 *
 * Output: {"unguarded": false, "prevents_silent_discards": false, "snake_attributes": true}.
 */

define('LARAVEL_START', microtime(true));

$root = getcwd();
require $root.'/vendor/autoload.php';

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

echo json_encode([
    'unguarded' => Illuminate\Database\Eloquent\Model::isUnguarded(),
    'prevents_silent_discards' => Illuminate\Database\Eloquent\Model::preventsSilentlyDiscardingAttributes(),
    'snake_attributes' => (bool) Illuminate\Database\Eloquent\Model::$snakeAttributes,
], JSON_THROW_ON_ERROR);
