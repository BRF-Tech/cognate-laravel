<?php

namespace App\Services;

// Settings whose key isn't written out.
class Settings
{
    public function given(string $key): mixed
    {
        return config($key);
    }

    public function givenOr(string $key): mixed
    {
        return config($key, 'none');
    }

    public function joined(string $name): mixed
    {
        return config('near.'.$name);
    }

    public function part(string $name): mixed
    {
        return config("far.o{$name}");
    }

    public function file(string $file): mixed
    {
        return config("{$file}.one", 'none');
    }

    public function under(string $name): mixed
    {
        return config("wide.{$name}", 'none');
    }
}
