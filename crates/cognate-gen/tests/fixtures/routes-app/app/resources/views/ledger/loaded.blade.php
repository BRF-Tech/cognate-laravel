<h1>{{ $barge->name }}</h1>
@foreach ($barge->anchors as $anchor)
<p>{{ $anchor->name }}</p>
@endforeach
@foreach ($barge->moorings as $anchor)
<p>{{ $anchor->name }} of {{ $anchor->barge->name }}</p>
@endforeach
