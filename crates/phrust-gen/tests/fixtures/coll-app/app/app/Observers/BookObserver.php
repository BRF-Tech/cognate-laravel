<?php

namespace App\Observers;

use App\Support\Trail;
use Illuminate\Database\Eloquent\Model;

class BookObserver
{
    public function created(Model $model): void
    {
        Trail::note('created', $model, $model->getAttributes());
    }
}
