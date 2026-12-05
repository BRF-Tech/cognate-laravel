<?php

namespace App\Models;

use App\Models\Scopes\TenantScope;
use Illuminate\Database\Eloquent\Builder;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\SoftDeletes;

class Post extends Model
{
    use SoftDeletes;

    protected $with = ['tags'];

    protected static function booted(): void
    {
        static::addGlobalScope(new TenantScope());
    }

    public function author()
    {
        return $this->belongsTo(User::class, 'author_id');
    }

    public function tags()
    {
        return $this->belongsToMany(Tag::class);
    }

    public function comments()
    {
        return $this->morphMany(Comment::class, 'commentable');
    }

    public function scopePopular(Builder $query): Builder
    {
        return $query->whereRaw('views > ?', [1000]);
    }

    public function getAuthorNameAttribute(): string
    {
        return $this->author->name;
    }

    public function __get($key)
    {
        return parent::__get($key);
    }
}
