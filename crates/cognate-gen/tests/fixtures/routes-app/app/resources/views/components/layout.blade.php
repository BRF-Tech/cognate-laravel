@props(['title' => 'Ledger', 'wide' => false])
<!doctype html>
<html>
<head><title>{{ $title }} - {{ config('app.name') }}</title></head>
<body>
    <nav>
        <a href="{{ route('ledger.show', 1) }}">First</a>
        @auth
            <b>{{ auth()->user()->name }}</b>
        @else
            <i>Nobody</i>
        @endauth
        @guest
            <a href="{{ url('/login') }}">Log in</a>
        @endguest
    </nav>
    @if (session('success'))
        <p>{{ session('success') }}</p>
    @endif
    @isset($side)
        <aside>{{ $side }}</aside>
    @endisset
    <main @if ($wide) class="wide" @endif>
        {{ $slot }}
    </main>
</body>
</html>
