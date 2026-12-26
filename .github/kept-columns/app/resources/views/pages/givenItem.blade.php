@foreach ($tags as $tag)
<x-rows :rows="$tag" />
@endforeach
