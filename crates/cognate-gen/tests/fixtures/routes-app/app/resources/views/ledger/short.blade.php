@forelse ($crews as $crew)
<p>{{ $crew->name }}</p>
@empty
<p>none</p>
@endforelse
{{ $crews->links() }}
