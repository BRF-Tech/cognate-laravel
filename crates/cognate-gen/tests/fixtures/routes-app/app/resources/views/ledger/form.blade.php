<x-layout title="New &amp; empty">
    @if ($errors->any())
        <p>{{ $errors->count() }}: {{ $errors->first() }}</p>
        <ul>
            @foreach ($errors->all() as $error)
                <li>{{ $error }}</li>
            @endforeach
        </ul>
    @endif
    <p>{!! nl2br(e($note)) !!}</p>
    <p>{!! request('tab') !!}|{!! '<b class="x" title=\'y\'>A &amp; B & C</b>' !!}|{{ '<b class="x" title=\'y\'>A &amp; B & C</b>' }}</p>
    <p>{{ new \Illuminate\Support\HtmlString('<i>"R" & \'D\'</i>') }}|{{ new \Illuminate\Support\HtmlString(request('tab')) }}</p>
    <p>@json($kinds) @json($note) @json(request('tab')) {{ json_encode($note) }}</p>
    <p>{{ \Illuminate\Support\Js::from($kinds) }} @js($note) @js(request('tab'))</p>
    <p>{{ Str::limit($note, 28) }}, {{ Str::limit($note, 5, '>') }}, {{ Str::limit($note) }}</p>
    <p>{{ request('tab') }} {{ request('tab', 'no "tab"') }} {{ request()->query('tab') }}</p>
    <form method="POST" action="{{ route('ledger.store') }}">
        <input name="name" value="{{ old('name', 'none') }}">
        @error('name')
            <span>{{ $message }}</span>
        @enderror
        <select name="kind">
            @foreach ($kinds as $kind)
                <option value="{{ $kind }}" @selected(old('kind') == $kind)>{{ $kind }}</option>
            @endforeach
        </select>
        @if ($errors->has('kind'))
            <span>{{ $errors->first('kind') }}</span>
        @endif
    </form>
</x-layout>
