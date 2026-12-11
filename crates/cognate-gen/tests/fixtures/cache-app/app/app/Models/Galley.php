<?php

namespace App\Models;

use App\Models\Concerns\HasGalleyCasts;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Support\Facades\Cache;

/** A ferry's galley: its stores, a collection by a cast its trait declares. */
class Galley extends Model
{
    use HasGalleyCasts;

    protected $guarded = [];

    /**
     * The stores, kept until they change: `serialize()` writes the cast's collection as an object.
     *
     * @return array<string, mixed>
     */
    public function storesKept(): array
    {
        return Cache::rememberForever("galley:{$this->id}:stores", function (): array {
            return ['stores' => $this->stores];
        });
    }
}
