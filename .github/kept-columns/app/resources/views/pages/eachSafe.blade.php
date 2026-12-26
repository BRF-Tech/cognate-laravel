@foreach ($tags as $tag)
<p>{{ $tag->lantern?->name }}</p>
@endforeach
