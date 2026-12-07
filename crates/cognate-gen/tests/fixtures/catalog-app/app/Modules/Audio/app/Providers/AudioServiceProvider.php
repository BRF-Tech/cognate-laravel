<?php

namespace Modules\Audio\Providers;

use App\Formats\Contracts\LendingFormat;
use App\Formats\FormatProvider;
use Modules\Audio\Formats\AudioFormat;

class AudioServiceProvider extends FormatProvider
{
    protected function format(): LendingFormat
    {
        return new AudioFormat;
    }
}
