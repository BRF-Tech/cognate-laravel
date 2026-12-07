<?php

namespace Tests\Support;

use Illuminate\Foundation\Http\FormRequest;
use Illuminate\Validation\Rule;

/**
 * The input of `POST /note-tags`, which no test sends: `cognate-diff smoke` builds a valid one from
 * these rules once the validator has rejected its request without input.
 */
class NoteTagRequest extends FormRequest
{
    public function authorize(): bool
    {
        return true;
    }

    /**
     * @return array<string, mixed>
     */
    public function rules(): array
    {
        return [
            'note_id' => ['required', 'integer', 'exists:notes,id'],
            'label' => 'required|string|min:7|max:24',
            'tone' => ['required', Rule::in(['calm', 'loud'])],
            'pinned' => 'boolean',
        ];
    }
}
