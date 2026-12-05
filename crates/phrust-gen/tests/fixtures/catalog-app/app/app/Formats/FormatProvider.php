<?php

namespace App\Formats;

use App\Formats\Contracts\LendingFormat;
use Illuminate\Support\ServiceProvider;

/** The provider every format module extends: it puts the module's format on the shelf. */
abstract class FormatProvider extends ServiceProvider
{
    abstract protected function format(): LendingFormat;

    public function boot(): void
    {
        $this->app->make(FormatShelf::class)->add($this->format());
    }
}
