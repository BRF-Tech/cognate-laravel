<?php

namespace App\Models;

use App\Enums\ParcelState;
use Illuminate\Database\Eloquent\Attributes\Scope;
use Illuminate\Database\Eloquent\Builder;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\SoftDeletes;

class Parcel extends Model
{
    use SoftDeletes;

    protected $guarded = [];

    protected function casts(): array
    {
        return ['state' => ParcelState::class];
    }

    public function scopeReceived(Builder $query): void
    {
        $query->where('state', ParcelState::Received);
    }

    public function scopeHeavy($query)
    {
        return $query->where('grams', '>=', 1000);
    }

    public function scopeUrgent(Builder $query): void
    {
        $query->where('state', '!=', ParcelState::Received->value);
        $query->where(fn ($q) => $q->where('grams', '<', 100)->orWhereNull('depot_id'));
    }

    public function scopeOver(Builder $query, int $grams = 900): void
    {
        $query->where('grams', '>', $grams);
    }

    public function scopeInState(Builder $query, ParcelState $state): void
    {
        $query->where('state', $state);
    }

    public function scopeAbove($query, $above)
    {
        return $query->when($above, function ($query, $above) {
            $query->where('grams', '>', $above);
        });
    }

    #[Scope]
    protected function near(Builder $query, int $grams, ?int $depot): void
    {
        $query->where(function ($q) use ($grams, $depot) {
            $q->where('grams', '<', $grams)->orWhere('depot_id', $depot);
        });
    }

    public function scopeLoose(Builder $query, int $grams): void
    {
        $query->where('grams', '<', $grams)->orWhereNull('depot_id')->orderBy('id');
    }

    public function scopeTangled(Builder $query): void
    {
        $query->where('grams', '<', 100)->where('state', 'packed')->orWhereNull('depot_id');
    }

    public function scopeElse(Builder $query): void
    {
        $query->orWhere('grams', 90);
    }

    public function scopeOdd(Builder $query, bool $odd): void
    {
        if ($odd) {
            $query->where('grams', '<', 100);
        }
    }

    #[Scope]
    protected function light(Builder $query): void
    {
        $query->where('grams', '<', 1000)->latest('id');
    }
}
