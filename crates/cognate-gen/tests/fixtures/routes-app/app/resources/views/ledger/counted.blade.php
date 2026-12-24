@foreach ($barges as $barge)
<p>{{ $barge->name }}: {{ $barge->crews_count }}</p>
@endforeach
{{ $barges->links() }}
