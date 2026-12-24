@foreach ($crews as $crew)
<p>{{ $loop->iteration }}. {{ $crew->name }} of {{ $crew->barge->name }}</p>
@endforeach
<i>{{ $crews->total() }} on {{ $crews->lastPage() }}</i>
{{ $crews->links() }}
