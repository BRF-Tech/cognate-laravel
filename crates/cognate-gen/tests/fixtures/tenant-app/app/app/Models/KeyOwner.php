<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;
use Illuminate\Database\Eloquent\Relations\HasMany;
use Stancl\Tenancy\Database\Concerns\CentralConnection;

/** The rows of key_index on the central connection, in a tenant too, as the tenants they belong to. */
class KeyOwner extends Model
{
    use CentralConnection;

    protected $table = 'key_index';

    public function tenant(): BelongsTo
    {
        return $this->belongsTo(Tenant::class);
    }

    /** Every key of the same tenant, this one too. */
    public function keys(): HasMany
    {
        return $this->hasMany(KeyOwner::class, 'tenant_id', 'tenant_id');
    }
}
