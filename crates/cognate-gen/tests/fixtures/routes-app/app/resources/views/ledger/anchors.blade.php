@foreach ($anchors as $anchor)
<p>{{ $anchor->name }}: {{ $anchor->barge->name }}</p>
@endforeach
