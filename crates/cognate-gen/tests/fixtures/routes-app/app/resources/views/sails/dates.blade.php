<p>{{ $barge->builtAt()->format('d M Y H:i') }} {{ $barge->sailedAt()?->format('Y') }}</p>
<p>{{ $barge->updated_at ? $barge->updated_at->format('Y') : 'never' }}</p>
@if ($barge->sailedAt())
<p>sailed in {{ $barge->sailedAt()->format('Y') }}</p>
@endif
<p>{{ $barge->sailedAt() === null ? 'in dock' : 'gone' }} {{ $barge->sailedAt() != null ? 'gone' : 'in dock' }} {{ $barge->builtAt() && ! $barge->sailedAt() ? 'new' : 'old' }}</p>
