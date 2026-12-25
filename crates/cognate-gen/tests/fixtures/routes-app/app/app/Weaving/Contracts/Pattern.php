<?php

declare(strict_types=1);

namespace App\Weaving\Contracts;

/** A pattern: its identifier and the class of the loom that weaves it. */
interface Pattern
{
    public function id(): string;

    public function loomClass(): string;
}
