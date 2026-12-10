<?php

namespace App\Console\Commands;

use App\Models\Post;
use Illuminate\Console\Attributes\Description;
use Illuminate\Console\Command;

/** Laravel 13's `#[Description]` gives the help text, as `$description` does. */
#[Description('Print how many drafts there are.')]
class CountDrafts extends Command
{
    protected $signature = 'drafts:count';

    public function handle(): int
    {
        $this->info('Drafts: '.Post::query()->where('published', false)->count());

        return self::SUCCESS;
    }
}
