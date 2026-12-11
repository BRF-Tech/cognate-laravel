<?php

namespace App\Models;

/** Binds by its handle, from the app parent class. */
class Crest extends HandledModel
{
    protected $fillable = ['handle', 'label'];
}
