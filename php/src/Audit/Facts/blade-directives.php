<?php

declare(strict_types=1);

/*
 * Runs in the app's directory (the work copy): boots the app the way `artisan` does and prints,
 * as JSON, the names of the Blade directives it and its packages registered (`Blade::directive()`,
 * `Blade::if()`), sorted. Blade prints an `@word` it has no directive for as text.
 *
 * Output: ["admin", "elseadmin", "endadmin", "money", "unlessadmin"]
 */

define('LARAVEL_START', microtime(true));

$root = getcwd();
require $root.'/vendor/autoload.php';

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

$names = $app->bound('blade.compiler') ? array_map('strval', array_keys($app->make('blade.compiler')->getCustomDirectives())) : [];
sort($names, SORT_STRING);

echo json_encode($names, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR);
