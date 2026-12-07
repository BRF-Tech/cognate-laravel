<?php

namespace App\Console\Commands;

use Illuminate\Console\Command;
use Illuminate\Filesystem\Filesystem;

class LoadDefinition extends Command
{
    protected $signature = 'definitions:load {name}';

    protected $description = 'Load a definition file by name and print its label.';

    public function handle(Filesystem $files): int
    {
        $path = base_path('definitions/'.$this->argument('name').'.php');
        if (! $files->exists($path)) {
            return self::FAILURE;
        }

        $definition = require $path;
        $this->info(call_user_func($definition['label']));

        return self::SUCCESS;
    }
}
