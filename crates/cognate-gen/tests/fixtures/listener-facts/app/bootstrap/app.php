<?php

use Illuminate\Foundation\Application;

return Application::configure(basePath: dirname(__DIR__))
    ->withProviders(require __DIR__.'/providers.php', withBootstrapProviders: false)
    ->withExceptions()
    ->create();
