<x-layout>
    <h1>{{ $barge->name }}</h1>
    <a href="{{ route('ledger.barge', $barge) }}">By model</a>
    <a href="{{ route('ledger.barge', $barge->id) }}">By key</a>
    <p>{{ $barge->created_at->format('d M Y, D') }} and {{ $barge->created_at->format('l jS F y') }}</p>
    <p>{{ $barge->updated_at?->format('Y-m-d') }}</p>
</x-layout>
