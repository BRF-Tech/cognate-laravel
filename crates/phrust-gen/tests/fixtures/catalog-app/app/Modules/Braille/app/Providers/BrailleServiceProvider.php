<?php

namespace Modules\Braille\Providers;

use App\Formats\Contracts\LendingFormat;
use App\Formats\FormatProvider;
use Modules\Braille\Formats\BrailleFormat;

class BrailleServiceProvider extends FormatProvider
{
    protected function format(): LendingFormat
    {
        return new BrailleFormat;
    }
}
