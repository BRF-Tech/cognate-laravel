<?php

namespace App\Enums;

/** Who or what a fare is for. */
enum FareKind: string
{
    case Adult = 'adult';
    case Child = 'child';
    case Bicycle = 'bicycle';
}
