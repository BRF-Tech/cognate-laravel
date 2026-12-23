<x-layout :title="$title" wide>
    <x-slot:side>
        <a href="{{ route('ledger.show', ['page' => $page + 1, 'tab' => 'a b', 'q' => 'x&y']) }}">Next</a>
    </x-slot:side>

    <ul>
        @foreach ($rows as $name => $count)
            <x-ledger.row :name="$name" :count="$count" :last-one="$loop->last">no. {{ $loop->iteration }}</x-ledger.row>
        @endforeach
        <x-ledger.row name="a &amp; b" />
        <x-ledger.row :name="$title" :count="$gone"/>
    </ul>
    <x-note kind="plain">
        Slots <b>keep</b> their HTML, {{ '<not this>' }}.
    </x-note>
    <a href="{{ route('ledger.show', $page) }}">This</a>
    <a href="{{ route('ledger.form') }}">Form</a>
</x-layout>
