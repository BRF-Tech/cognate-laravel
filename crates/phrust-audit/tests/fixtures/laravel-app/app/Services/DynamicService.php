<?php

namespace App\Services;

use Illuminate\Support\Facades\Validator;

class DynamicService
{
    public function __call($method, $arguments)
    {
        return $this->{$method}(...$arguments);
    }

    public static function __callStatic($method, $arguments)
    {
        return (new static())->$method(...$arguments);
    }

    public function run(object $target, string $property, string $class, callable $callback, array $input)
    {
        eval('return 1;');
        $name = 'value';
        $value = $$name;
        $read = $target->$property;
        $instance = new $class();
        $length = call_user_func('strlen', $property);
        $callback();
        Validator::make($input, ['email' => 'required|email'])->validate();
        $service = app(self::class);

        return [$value, $read, $instance, $length, $service];
    }
}
