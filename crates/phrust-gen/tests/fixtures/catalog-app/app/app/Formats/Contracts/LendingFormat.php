<?php

namespace App\Formats\Contracts;

/** A format the library lends in (print, audio, ...): each module brings one. */
interface LendingFormat
{
    /** The format's stable key, the catalog's `formats.key`. */
    public function key(): string;

    /** The name the catalog shows. */
    public function label(): string;

    /** The revision of the format's lending rules. */
    public function revision(): string;

    /** The reader app's entry point for the format. */
    public function reader(): string;
}
