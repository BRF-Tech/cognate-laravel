<!DOCTYPE html>
<html>
<head>
    <title>{{ $shelf->caption('en') }}</title>
    @php($tone = $card['tone'] ?? 'plain')
</head>
<body class="{{ $tone }}">
    <h1>{{ $shelf->caption('en') }} / {{ $shelf->caption('fr') }}</h1>
    <script>
        window.card = {{ \Illuminate\Support\Js::from($card) }};
        window.title = @js($shelf->name);
    </script>
    @vite(['resources/js/card.js'])
</body>
</html>
