<x-layout>
    <h1>{{ $barge->name }}</h1>
    <a href="{{ route('ledger.barge', $barge) }}">By model</a>
    <a href="{{ route('ledger.barge', $barge->id) }}">By key</a>
</x-layout>
