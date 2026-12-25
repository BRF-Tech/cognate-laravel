<h1>The hall</h1>
@auth
<p>Welcome back, {{ auth()->user()->name }}.</p>
@endauth
@guest
<p>Welcome, guest.</p>
@endguest
