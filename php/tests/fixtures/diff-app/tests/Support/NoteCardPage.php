<?php

namespace Tests\Support;

use App\Models\Note;

/**
 * A page that binds its `{record}` itself (mount), through its resource: no model in its
 * signature, so only the resource tells `cognate-diff smoke` what `{record}` is.
 */
class NoteCardPage
{
    public ?Note $note = null;

    public static function getResource(): string
    {
        return NoteCards::class;
    }

    public function mount(string|int $record): void
    {
        $this->note = static::getResource()::card($record);
        abort_if($this->note === null, 404);
    }

    /**
     * @return array<string, mixed>
     */
    public function __invoke(string|int $record): array
    {
        $this->mount($record);

        return [
            'card' => $this->note->title,
            'words' => str_word_count((string) $this->note->body),
            'by' => $this->note->user_id,
        ];
    }
}
