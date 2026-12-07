<?php

namespace App\Console\Commands;

use App\Models\Post;
use Illuminate\Console\Command;

class CountPosts extends Command
{
    protected $signature = 'posts:count {label? : Printed before the count} {--published : Only published posts}';

    protected $description = 'Print how many posts there are.';

    public function handle(): int
    {
        $this->info('Posts: '.Post::query()->count());

        return self::SUCCESS;
    }
}
