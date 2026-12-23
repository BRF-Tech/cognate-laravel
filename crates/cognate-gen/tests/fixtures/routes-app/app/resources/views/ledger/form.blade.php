<x-layout title="New &amp; empty">
    @if ($errors->any())
        <p>{{ $errors->count() }}: {{ $errors->first() }}</p>
        <ul>
            @foreach ($errors->all() as $error)
                <li>{{ $error }}</li>
            @endforeach
        </ul>
    @endif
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
