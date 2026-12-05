<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A chapter of a part. */
class Chapter extends Model
{
    protected $fillable = ['edition_id', 'part_id', 'code', 'title', 'position', 'pages'];

    /** @return array<string, mixed> */
    public function toOutlineRow(): array
    {
        return ['code' => $this->code, 'title' => $this->title, 'pages' => $this->pages];
    }
}
