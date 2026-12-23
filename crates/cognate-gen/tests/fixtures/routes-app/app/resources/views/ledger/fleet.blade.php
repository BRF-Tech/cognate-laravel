@foreach ($barges as $barge)
<h2>{{ $barge->name }}</h2>
@forelse ($barge->anchors as $anchor)
<p>{{ $loop->iteration }}. {{ $anchor->name }} of {{ $anchor->barge->name }}</p>
@empty
<p>none</p>
@endforelse
@endforeach
