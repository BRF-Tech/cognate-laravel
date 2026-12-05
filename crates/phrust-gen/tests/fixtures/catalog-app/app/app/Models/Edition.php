<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;
use Illuminate\Support\Facades\Cache;

/** An edition of the reading-room guide, its parts and chapters. */
class Edition extends Model
{
    protected $fillable = ['title', 'active'];

    protected function casts(): array
    {
        return ['active' => 'boolean'];
    }

    public function parts(): HasMany
    {
        return $this->hasMany(Part::class)->orderBy('position');
    }

    public function chapters(): HasMany
    {
        return $this->hasMany(Chapter::class)->orderBy('position');
    }

    /**
     * The guide's outline: each part with its chapters, read once and then kept.
     *
     * @return array<int, array<string, mixed>>
     */
    public function outline(): array
    {
        return Cache::rememberForever($this->outlineKey(), function (): array {
            $chapters = $this->chapters()->get()->groupBy('part_id');

            return $this->parts()->get()->map(fn (Part $part) => [
                'code' => $part->code,
                'title' => $part->title,
                'chapters' => ($chapters[$part->id] ?? collect())
                    ->sortBy('position')
                    ->map(fn (Chapter $chapter) => $chapter->toOutlineRow())
                    ->values()
                    ->all(),
            ])->all();
        });
    }

    public function outlineKey(): string
    {
        return "edition:{$this->id}:outline";
    }
}
