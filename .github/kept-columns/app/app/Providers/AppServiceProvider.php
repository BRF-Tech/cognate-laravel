<?php

namespace App\Providers;

use Illuminate\Database\Eloquent\Builder;
use Illuminate\Support\Collection;
use Illuminate\Support\ServiceProvider;
use Illuminate\Support\Str;

class AppServiceProvider extends ServiceProvider
{
    public function boot(): void
    {
        config(['far.booted' => 'provider']);
        Builder::macro('active', function () {
            return $this->where('code', '<>', 'A7');
        });
        Builder::macro('whereNotIn', function ($column, $values) {
            return $this->whereIn($column, $values);
        });
        Str::macro('upper', fn ($value) => 'macro');
        Collection::macro('pluck', fn ($value) => 'macro');
    }
}
