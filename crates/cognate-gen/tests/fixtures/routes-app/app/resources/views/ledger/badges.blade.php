@foreach ($badges as $badge)
<p>@if ($badge->crew){{ $badge->crew->name }}@else nobody @endif</p>
@endforeach
