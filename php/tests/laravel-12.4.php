<?php

declare(strict_types=1);

/*
 * The static state of Laravel's own middleware in laravel/framework 12.4.1, for run.php: the
 * properties and the methods that fill them, nothing else.
 */

namespace Illuminate\Http\Middleware {
    class HandleCors {}

    class TrustProxies
    {
        protected static $alwaysTrustProxies;

        protected static $alwaysTrustHeaders;

        public static function at(array|string $proxies): void {}

        public static function withHeaders(int $headers): void {}
    }
}

namespace Illuminate\Foundation\Http\Middleware {
    class TrimStrings
    {
        protected static $neverTrim = [];

        protected static $skipCallbacks = [];

        public static function except($attributes): void {}

        public static function skipWhen($callback): void
        {
            static::$skipCallbacks[] = $callback;
        }
    }

    class PreventRequestsDuringMaintenance
    {
        protected $except = [];

        protected static $neverPrevent = [];

        public function handle($request, $next) {}

        public function getExcludedPaths()
        {
            return array_merge($this->except, static::$neverPrevent);
        }

        public static function except($uris): void
        {
            static::$neverPrevent = array_merge(static::$neverPrevent, (array) $uris);
        }
    }

    class ConvertEmptyStringsToNull
    {
        protected static $skipCallbacks = [];

        public static function skipWhen($callback): void
        {
            static::$skipCallbacks[] = $callback;
        }
    }
}

namespace Illuminate\Cookie\Middleware {
    class EncryptCookies
    {
        protected static $neverEncrypt = [];

        protected static $serialize = false;

        public static function except($cookies): void {}
    }
}

namespace Illuminate\Routing\Middleware {
    class ValidateSignature
    {
        protected static $neverValidate = [];

        public static function except($parameters): void {}
    }
}

namespace Illuminate\Auth\Middleware {
    class Authenticate
    {
        protected static $redirectToCallback;

        public static function redirectUsing(callable $redirectToCallback): void {}
    }

    class RedirectIfAuthenticated
    {
        protected static $redirectToCallback;

        public static function redirectUsing(callable $redirectToCallback): void {}
    }
}
