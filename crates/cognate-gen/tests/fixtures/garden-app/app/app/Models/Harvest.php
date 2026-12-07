<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** What a bed gave on one day. */
class Harvest extends Model
{
    protected $fillable = ['picked_on', 'grams'];

    protected function casts(): array
    {
        return ['picked_on' => 'date', 'grams' => 'integer'];
    }

    public function summary(): string
    {
        return 'harvest of '.$this->grams.' g';
    }
}
