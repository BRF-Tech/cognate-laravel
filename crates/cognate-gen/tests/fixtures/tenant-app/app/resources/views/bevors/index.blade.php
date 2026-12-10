<ul>
@foreach ($bevors as $bevor)
    <li>{{ $bevor->label }} ({{ $bevor->rating }})</li>
@endforeach
</ul>
