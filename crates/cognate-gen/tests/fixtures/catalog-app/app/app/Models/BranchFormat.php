<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** Which formats a branch lends: one row per branch and format, on by default. */
class BranchFormat extends Model
{
    protected $fillable = ['branch_id', 'format_key', 'active'];

    protected function casts(): array
    {
        return ['active' => 'boolean'];
    }

    /** Makes sure the branch has a row for every format; rows switched off stay off. */
    public static function assignAll(int $branchId): void
    {
        Format::query()->pluck('key')->each(function (string $key) use ($branchId): void {
            static::query()->firstOrCreate(
                ['branch_id' => $branchId, 'format_key' => $key],
                ['active' => true],
            );
        });
    }
}
