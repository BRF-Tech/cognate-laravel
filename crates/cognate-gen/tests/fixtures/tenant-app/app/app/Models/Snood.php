<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): its constructor writes `$this->hidden`, so which columns its JSON has can't be read from its source. */
class Snood extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    public function __construct(array $attributes = [])
    {
        parent::__construct($attributes);

        $this->hidden[] = 'code';
    }
}
