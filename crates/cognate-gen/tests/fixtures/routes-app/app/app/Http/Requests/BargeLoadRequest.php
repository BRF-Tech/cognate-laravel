<?php

namespace App\Http\Requests;

use Illuminate\Foundation\Http\FormRequest;

class BargeLoadRequest extends FormRequest
{
    public function authorize(): bool
    {
        return $this->input('crew') !== 'none';
    }

    public function rules(): array
    {
        return ['name' => 'required|string'];
    }
}
