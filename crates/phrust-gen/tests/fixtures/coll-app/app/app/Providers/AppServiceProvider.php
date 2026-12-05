<?php

namespace App\Providers;

use App\Models\Book;
use App\Models\Shelf;
use App\Observers\BookObserver;
use Illuminate\Support\ServiceProvider;

class AppServiceProvider extends ServiceProvider
{
    private string $root = __DIR__.'/../..';

    public function boot(): void
    {
        Book::observe(BookObserver::class);
        Shelf::observe(BookObserver::class);

        $pages = $this->root.'/resources/catalog-views';
        if (is_dir($pages)) {
            $this->loadViewsFrom($pages, 'catalog');
        }
    }
}
