<?php

namespace App\Http\Requests;

use App\Enums\ParcelState;
use Illuminate\Foundation\Http\FormRequest;
use Illuminate\Validation\Rule;

class ParcelChangeRequest extends FormRequest
{
    public function authorize(): bool
    {
        return $this->input('crew') !== 'none';
    }

    public function rules(): array
    {
        return [
            'depot_id' => ['required', 'exists:depots,id'],
            'state' => ['required', Rule::enum(ParcelState::class)],
            'grams' => ['required', 'integer', Rule::unique('parcels')->ignore($this->route('parcel'))],
            'note' => ['nullable', 'string'],
        ];
    }
}
