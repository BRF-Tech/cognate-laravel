<?php

namespace App\Attributes;

use Attribute;

/** An attribute of the app's own: Eloquent doesn't read it, something else of the app may. */
#[Attribute(Attribute::TARGET_CLASS | Attribute::TARGET_METHOD)]
final class Audited
{
}
