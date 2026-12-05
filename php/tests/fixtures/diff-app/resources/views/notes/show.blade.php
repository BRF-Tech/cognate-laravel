<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="utf-8">
    <meta name="request-id" content="{{ $nonce }}">
    <title>{{ $note->title }}</title>
</head>
<body>
    <h1>{{ $note->title }}</h1>
    <p class="body">{{ $note->body }}</p>
    <p class="meta">Created {{ $note->created_at->toIso8601String() }} by {{ $note->user?->name ?? 'nobody' }}</p>
</body>
</html>
