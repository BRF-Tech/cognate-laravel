<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;

class Comment extends Model
{
    protected $fillable = ['body'];

    public function post(): BelongsTo
    {
        return $this->belongsTo(Post::class);
    }

    public function excerpt($length)
    {
        return substr($this->body, 0, $length);
    }
}
