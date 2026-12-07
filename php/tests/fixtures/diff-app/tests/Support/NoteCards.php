<?php

namespace Tests\Support;

use App\Models\Note;

/**
 * A resource in the shape `cognate-diff smoke` recognises: its pages bind `{record}` to this
 * model, by this record route key.
 */
class NoteCards
{
    public static function getModel(): string
    {
        return Note::class;
    }

    public static function getRecordRouteKeyName(): ?string
    {
        return 'title';
    }

    /**
     * The route-binding query scopes notes to the logged-in user, as a resource that hides other
     * users' records does: outside a request it finds none, and `cognate-diff smoke` takes the
     * model's own first row instead.
     *
     * @return \Illuminate\Database\Eloquent\Builder<Note>
     */
    public static function getRecordRouteBindingEloquentQuery(): \Illuminate\Database\Eloquent\Builder
    {
        return Note::query()->where('user_id', auth()->id());
    }

    public static function card(string|int $key): ?Note
    {
        return Note::query()->where(static::getRecordRouteKeyName(), $key)->first();
    }
}
