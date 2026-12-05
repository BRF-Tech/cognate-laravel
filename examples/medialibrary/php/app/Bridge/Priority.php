<?php

namespace App\Bridge;

enum Priority: int
{
    case Low = 1;
    case Normal = 2;
    case High = 3;
}
