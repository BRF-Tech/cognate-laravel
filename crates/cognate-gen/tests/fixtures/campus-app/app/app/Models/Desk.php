<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A desk of a campus, one per label; a desk switched off stays off. */
class Desk extends Model
{
    protected $fillable = ['campus_id', 'label', 'active'];

    protected function casts(): array
    {
        return ['active' => 'boolean'];
    }

    public static function assignTo(string $campusId): void
    {
        Label::query()->pluck('name')->each(function (string $name) use ($campusId): void {
            static::query()->firstOrCreate(
                ['campus_id' => $campusId, 'label' => $name],
                ['active' => true],
            );
        });
    }
}
