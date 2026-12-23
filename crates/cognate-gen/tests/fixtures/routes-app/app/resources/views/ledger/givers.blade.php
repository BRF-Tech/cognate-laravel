@foreach ($badges as $badge)
<p>{{ $badge->giver->name }}</p>
@endforeach
