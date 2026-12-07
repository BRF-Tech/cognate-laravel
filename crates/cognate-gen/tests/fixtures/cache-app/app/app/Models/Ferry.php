<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;
use Illuminate\Support\Facades\Cache;

/** A ferry line: its crossings in sailing order and its fares. */
class Ferry extends Model
{
    protected $fillable = ['name', 'active', 'notes'];

    protected function casts(): array
    {
        return ['active' => 'boolean'];
    }

    public function crossings(): HasMany
    {
        return $this->hasMany(Crossing::class)->orderBy('position');
    }

    public function fares(): HasMany
    {
        return $this->hasMany(Fare::class)->orderBy('position');
    }

    /**
     * The printed timetable: read from the crossings once, then kept until a crossing changes.
     *
     * @return array<string, mixed>
     */
    public function timetable(): array
    {
        return Cache::rememberForever($this->timetableKey(), function (): array {
            $fares = $this->fares()->get()->groupBy('ferry_id');

            return [
                'ferry' => $this->name,
                'running' => $this->active,
                'notes' => $this->notes,
                'stops' => $this->crossings()->get()->map(fn (Crossing $crossing) => [
                    'port' => $crossing->port,
                    'minutes' => $crossing->minutes,
                    'extras' => $crossing->extras ?? [],
                ])->all(),
                'fares' => ($fares[$this->id] ?? collect())
                    ->sortBy('position')
                    ->map(fn (Fare $fare) => $fare->toTimetableRow())
                    ->values()
                    ->all(),
            ];
        });
    }

    public function timetableKey(): string
    {
        return "ferry:{$this->id}:timetable";
    }

    public function forgetTimetable(): void
    {
        Cache::forget($this->timetableKey());
    }

    /** How many fares the line sells, counted at most every ten minutes. */
    public function fareCount(): int
    {
        return Cache::remember("ferry:{$this->id}:fare-count", 600, function (): int {
            return $this->fares()->count();
        });
    }

    /**
     * When the line was set up: a date, which `serialize()` writes as an object.
     *
     * @return array<string, mixed>
     */
    public function since(): array
    {
        return Cache::rememberForever("ferry:{$this->id}:since", function (): array {
            return ['since' => $this->created_at];
        });
    }
}
