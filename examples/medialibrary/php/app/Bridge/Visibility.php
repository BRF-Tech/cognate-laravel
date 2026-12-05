<?php

namespace App\Bridge;

enum Visibility: string
{
    case Public = 'public';
    case Private = 'private';
    case Unlisted = 'unlisted';
}
