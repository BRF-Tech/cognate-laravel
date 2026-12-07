<!DOCTYPE html>
<html lang="{{ str_replace('_', '-', app()->getLocale()) }}">
<head><title>{{ __('messages.nested.title') }}</title></head>
<body>
    <h1>{{ __('messages.welcome', ['name' => $user]) }}</h1>
    <p>{{ __('Good morning, :name', ['name' => $user]) }}</p>
    <p>@lang('messages.quote')</p>
    <p>{{ trans_choice('messages.items', $n) }}</p>
    <p>{{ trans_choice('messages.apples', $n, [], 'en') }}</p>
    @if (app()->isLocale('tr'))
    <p>{{ __('Hello') }}</p>
    @endif
</body>
</html>
