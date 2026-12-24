<?php

namespace App\Http\Requests;

use Illuminate\Foundation\Http\FormRequest;

class BookShelveRequest extends FormRequest
{
    public function authorize(): bool
    {
        return $this->input('crew') !== 'none';
    }

    public function rules(): array
    {
        return ['title' => 'required|string|max:9', 'pages' => 'required|integer', 'note' => 'nullable|string'];
    }
}
