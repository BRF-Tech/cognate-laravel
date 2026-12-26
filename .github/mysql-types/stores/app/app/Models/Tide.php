<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Support\Facades\Cache;

class Tide extends Model
{
    public $timestamps = false;

    protected $fillable = ['spot', 'level'];

    /** How many tides are as high, counted at most every ten minutes. */
    public function peers(): int
    {
        return Cache::remember("tide:{$this->id}:peers", 600, function (): int {
            return Tide::where('level', '>=', $this->level)->count();
        });
    }

    /** Kept until it is forgotten. */
    public function card(): array
    {
        return Cache::rememberForever("tide:{$this->id}:card", function (): array {
            return ['spot' => $this->spot, 'level' => $this->level, 'high' => $this->level > 4, 'half' => 0.5, 'none' => null];
        });
    }

    public function forgetCard(): void
    {
        Cache::forget("tide:{$this->id}:card");
    }
}
