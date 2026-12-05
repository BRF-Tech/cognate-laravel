<?php

namespace Modules\Print\Providers;

use App\Formats\Contracts\LendingFormat;
use App\Formats\FormatProvider;
use Modules\Print\Formats\PrintFormat;

class PrintServiceProvider extends FormatProvider
{
    protected function format(): LendingFormat
    {
        return new PrintFormat;
    }
}
