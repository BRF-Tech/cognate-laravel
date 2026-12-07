<?php

namespace App\Models;

use Acme\Attachments\HasAttachments;
use Illuminate\Database\Eloquent\Model;

class Order extends Model
{
    use HasAttachments;

    protected $fillable = ['reference'];
}
