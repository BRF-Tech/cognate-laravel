<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;

/** A billing partner that wants to hear about its paid invoices. */
class Partner extends Model
{
    protected $fillable = ['name', 'callback_url', 'shared_secret', 'key_label', 'enabled'];

    public function notices(): HasMany
    {
        return $this->hasMany(PartnerNotice::class);
    }

    protected function casts(): array
    {
        return [
            'enabled' => 'boolean',
        ];
    }
}
