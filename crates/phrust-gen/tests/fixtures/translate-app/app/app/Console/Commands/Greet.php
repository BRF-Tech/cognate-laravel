<?php

namespace App\Console\Commands;

use Illuminate\Console\Command;

class Greet extends Command
{
    protected $signature = 'greet';

    protected $description = 'Greet someone in the configured locale.';

    public function handle(): int
    {
        $this->info(__('messages.welcome', ['name' => 'console']));
        $this->line(app()->getLocale());

        return self::SUCCESS;
    }
}
