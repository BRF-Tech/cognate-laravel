<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="utf-8">
    <meta name="csrf-token" content="{{ csrf_token() }}">
    <title>New note</title>
</head>
<body>
    <form method="POST" action="/notes">
        @csrf
        <label>Title <input name="title"></label>
        <label>Body <textarea name="body"></textarea></label>
        <button type="submit">Save</button>
    </form>
</body>
</html>
