<h1>The hall</h1>
@auth
<p>Welcome back, {{ auth()->user()->name }}.</p>
<form method="POST" action="/logout">
    @csrf
    <button type="submit">Leave</button>
</form>
@endauth
@guest
<p>Welcome, guest.</p>
@endguest
