<?php

namespace App\Models;

use App\Models\Concerns\HasSlug;
use Illuminate\Database\Eloquent\Builder;
use Illuminate\Database\Eloquent\Casts\Attribute;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;
use Illuminate\Database\Eloquent\Relations\HasMany;

class Post extends Model
{
    use HasSlug;

    protected $fillable = ['title', 'body', 'published_at', 'meta'];

    protected $casts = [
        'published_at' => 'datetime',
        'meta' => 'array',
    ];

    /**
     * @return BelongsTo<User, $this>
     */
    public function author(): BelongsTo
    {
        return $this->belongsTo(User::class, 'author_id');
    }

    public function comments(): HasMany
    {
        return $this->hasMany(Comment::class);
    }

    /**
     * @param  Builder<Post>  $query
     */
    public function scopePublished(Builder $query): void
    {
        $query->whereNotNull('published_at');
    }

    protected function titleUpper(): Attribute
    {
        return Attribute::make(get: fn (): string => strtoupper($this->title));
    }

    public function summary(int $length = 80): string
    {
        return mb_substr($this->body ?? '', 0, $length);
    }

    public function wordCount()
    {
        return str_word_count((string) $this->body);
    }

    public function isRecent(mixed $now = null): bool
    {
        return $this->published_at !== null && $this->published_at->greaterThan(now()->subDays(7));
    }
}
