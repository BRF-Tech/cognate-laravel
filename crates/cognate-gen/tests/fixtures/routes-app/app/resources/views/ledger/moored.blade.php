<h1>{{ $barge->name }}</h1>
@foreach ($barge->anchors as $anchor)
<p>{{ $anchor->name }}: {{ $anchor->barge->name }}</p>
@endforeach
@foreach ($barge->ports as $port)
<p>calls at {{ $port->name }}</p>
@endforeach
@if (file_exists(public_path('build/manifest.json')) || file_exists(public_path('hot')))
<p>built</p>
@else
<p>plain</p>
@endif
