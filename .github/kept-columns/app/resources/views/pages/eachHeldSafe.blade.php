@foreach ($lanterns as $lantern)
<p>{{ $lantern?->name }}</p>
<p>{{ $lantern->name ?? 'none' }}</p>
@isset($lantern->name)
<p>{{ $lantern->name }}</p>
@endisset
@endforeach
