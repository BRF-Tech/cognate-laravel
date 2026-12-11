<?php

namespace App\Http\Requests;

use Illuminate\Foundation\Http\FormRequest;

/** A form request: the container runs `authorize()` and `rules()` when it resolves it, before the handler. */
class PingRequest extends FormRequest
{
    public function authorize(): bool
    {
        return false;
    }

    public function rules(): array
    {
        return ['note' => ['required', 'string']];
    }
}
