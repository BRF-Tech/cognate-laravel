<?php

namespace App\Support;

interface Format
{
    /** The class that renders this format, resolved from the container. */
    public function renderer(): string;
}
