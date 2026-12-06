<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="utf-8">
    <meta name="csrf-token" content="{{ csrf_token() }}">
    <title>Night log</title>
</head>
<body>
    <p>Observations: {{ $count }}</p>
    <form method="POST" action="/observations">
        @csrf
        <label>Target <input name="target"></label>
        <button type="submit">Log</button>
    </form>
</body>
</html>
