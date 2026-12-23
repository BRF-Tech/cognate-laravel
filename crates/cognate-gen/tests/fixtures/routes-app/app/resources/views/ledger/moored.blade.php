<h1>{{ $barge->name }}</h1>
@foreach ($barge->anchors as $anchor)
<p>{{ $anchor->name }}: {{ $anchor->barge->name }}</p>
@endforeach
