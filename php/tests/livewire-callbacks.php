<?php

declare(strict_types=1);

/*
 * The part of livewire/livewire's HandleRequests that gives two of Laravel's middleware a callback,
 * for run.php: the methods as 3.0.0 to 4.x write them, and one more callback that isn't theirs.
 */

namespace Livewire\Mechanisms\HandleRequests;

class HandleRequests
{
    function skipRequestPayloadTamperingMiddleware()
    {
        \Illuminate\Foundation\Http\Middleware\ConvertEmptyStringsToNull::skipWhen(function () {
            return $this->isLivewireRequest();
        });

        \Illuminate\Foundation\Http\Middleware\TrimStrings::skipWhen(function () {
            return $this->isLivewireRequest();
        });
    }

    function isLivewireRequest()
    {
        return request()->hasHeader('X-Livewire');
    }

    function skipAnother()
    {
        \Illuminate\Foundation\Http\Middleware\TrimStrings::skipWhen(function () {
            return ! $this->isLivewireRequest();
        });
    }
}
