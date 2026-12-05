<?php

namespace App\Models;

use App\Enums\FareKind;
use Illuminate\Database\Eloquent\Model;

/** A fare a ferry line sells. */
class Fare extends Model
{
    protected $fillable = ['ferry_id', 'label', 'kind', 'price', 'position', 'bike'];

    protected function casts(): array
    {
        return ['kind' => FareKind::class, 'price' => 'float', 'bike' => 'boolean'];
    }

    /** @return array<string, mixed> */
    public function toTimetableRow(): array
    {
        return [
            'label' => $this->label,
            'kind' => $this->kind->value,
            'price' => $this->price,
            'bike' => $this->bike,
        ];
    }
}
