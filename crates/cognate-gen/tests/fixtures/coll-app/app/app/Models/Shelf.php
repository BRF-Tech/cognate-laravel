<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;

class Shelf extends Model
{
    protected $guarded = [];

    protected function casts(): array
    {
        return ['labels' => 'array', 'opens_at' => 'datetime'];
    }

    public function books(): HasMany
    {
        return $this->hasMany(Book::class);
    }

    public function nameIn(string $locale): string
    {
        return $this->labels[$locale] ?? $this->name;
    }

    /** The card's caption in a language: its label there, else the shelf's name. */
    public function caption(string $lang): string
    {
        return $this->labels[$lang] ?? $this->name;
    }

    /** A view must not call this one: it writes. */
    public function stamp(): string
    {
        $this->mark();

        return $this->name;
    }

    private function mark(): void
    {
        $this->touch();
    }
}
