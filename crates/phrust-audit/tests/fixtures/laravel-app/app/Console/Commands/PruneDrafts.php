<?php

namespace App\Console\Commands;

use Illuminate\Console\Command;
use Illuminate\Support\Facades\DB;

class PruneDrafts extends Command
{
    protected $signature = 'posts:prune-drafts';

    public function handle(): int
    {
        DB::statement('delete from posts where published_at is null');

        return self::SUCCESS;
    }
}
