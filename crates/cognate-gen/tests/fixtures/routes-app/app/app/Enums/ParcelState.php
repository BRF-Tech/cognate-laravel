<?php

namespace App\Enums;

enum ParcelState: string
{
    case Packed = 'packed';
    case OnTheWay = 'on the way';
    case Received = 'received';
}
