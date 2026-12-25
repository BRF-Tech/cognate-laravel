<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Support\Carbon;

class Barge extends Model
{
    protected $guarded = [];

    public function anchors()
    {
        return $this->hasMany(Anchor::class);
    }

    public function moorings()
    {
        return $this->hasMany(Anchor::class)->orderByDesc('name');
    }

    public function crews()
    {
        return $this->hasMany(Crew::class);
    }

    public function ports()
    {
        return $this->belongsToMany(Port::class);
    }

    public function motto(): ?string
    {
        return $this->name === 'bare' ? null : 'Sail <'.$this->name.'> & on';
    }

    public function berths(): int
    {
        return $this->id * 3;
    }

    public function share(): float
    {
        return $this->id * 0.25;
    }

    public function isBare(): bool
    {
        return $this->name === 'bare';
    }

    public function greeting(): string
    {
        return app()->getLocale().': '.$this->name;
    }

    public function label(string $of): string
    {
        return $of.' "'.$this->name.'"';
    }

    public function sides(): array
    {
        return ['port', 'a/b <c>', $this->name];
    }

    public function marks(): array
    {
        return ['name' => $this->name, 'number' => $this->id, 'gone' => null, 'half' => 0.5];
    }

    /** Reads a relation the handler doesn't load. */
    public function aboard(): int
    {
        return $this->crews->count();
    }

    public function builtAt(): ?Carbon
    {
        return $this->created_at;
    }

    public function sailedAt(): ?Carbon
    {
        return $this->updated_at;
    }

    public function flag(string $colour): string
    {
        if ($this->name === 'bare') {
            throw new \LogicException('No flag');
        }

        return $colour.' flag';
    }

    public function bow(): string
    {
        return $this->anchors()->where('name', 'bow')->firstOrFail()->name;
    }

    /** The view of its dock. */
    public function berth(): string
    {
        return $this->isBare() ? 'bare' : 'tall';
    }

    public function firstAnchor(): ?Anchor
    {
        return $this->anchors()->orderBy('id')->first();
    }

    public function lot(): int
    {
        return random_int(1, 1000000);
    }
}
