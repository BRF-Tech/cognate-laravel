<?php

declare(strict_types=1);

/*
 * Runs in the app's directory (the work copy): boots the app the way `artisan` does and prints,
 * as JSON, the macros it and its packages registered on the classes that pass a call they have no
 * method for on to another object, sorted: Laravel runs a macro there in place of the method. A
 * macro of the framework's own isn't listed (`Request::validate()`).
 *
 * Output: {"Illuminate\\Database\\Eloquent\\Builder": ["whereLike"]}
 */

define('LARAVEL_START', microtime(true));

$root = getcwd();
require $root.'/vendor/autoload.php';

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

$framework = realpath($root.'/vendor/laravel/framework').DIRECTORY_SEPARATOR;
$found = [];
foreach ([
    Illuminate\Database\Eloquent\Builder::class,
    Illuminate\Database\Eloquent\Relations\Relation::class,
    Illuminate\Database\DatabaseManager::class,
    Illuminate\Http\Client\Factory::class,
    Illuminate\Http\Request::class,
] as $class) {
    if (! property_exists($class, 'macros')) {
        continue;
    }
    foreach ((new ReflectionProperty($class, 'macros'))->getValue() as $name => $macro) {
        $file = $macro instanceof Closure ? (string) (new ReflectionFunction($macro))->getFileName() : '';
        if (! str_starts_with($file, $framework)) {
            $found[$class][] = (string) $name;
        }
    }
    if (isset($found[$class])) {
        sort($found[$class], SORT_STRING);
    }
}

echo json_encode((object) $found, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR);
