<?php

namespace App\Rules;

use Closure;
use Illuminate\Contracts\Validation\ValidationRule;

class Password implements ValidationRule
{
    public $implicit = true;

    public function validate(string $attribute, mixed $value, Closure $fail): void
    {
        if ($value !== 'open') {
            $fail('The :attribute is not the word.');
        }
    }
}
