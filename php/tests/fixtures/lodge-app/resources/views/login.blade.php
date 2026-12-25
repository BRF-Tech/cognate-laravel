<h1>The door</h1>
<form method="POST" action="/login">
    @csrf
    <input type="email" name="email" required>
    <input type="password" name="password" required>
    <input type="checkbox" name="remember" value="1">
    <button type="submit">Enter</button>
</form>
