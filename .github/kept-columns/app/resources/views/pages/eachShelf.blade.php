@foreach ($tags as $tag)
<p>{{ $tag->shelf->name }}</p>
@endforeach
