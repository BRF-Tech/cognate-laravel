<h1>The board</h1>
@if (session('status'))
<p>Pinned: {{ session('status') }}</p>
@endif
@error('title')
<p>{{ $message }}</p>
@enderror
<form method="POST" action="/board">
    @csrf
    <input type="text" name="title" value="{{ old('title') }}">
    <button type="submit">Pin</button>
</form>
