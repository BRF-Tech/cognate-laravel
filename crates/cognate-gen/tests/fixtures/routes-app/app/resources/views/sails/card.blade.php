<h1>{{ $barge->motto() ?? 'none' }}</h1>
<p>{!! $barge->motto() !!}|{{ $barge->motto() }}</p>
<p>{{ $barge->berths() }} {{ $barge->share() }} [{{ $barge->isBare() }}] {{ $barge->greeting() }}</p>
@if ($barge->isBare())
<p>bare</p>
@elseif ($barge->berths() === 21)
<p>three for each</p>
@endif
<p title="{{ $barge->label("a") }}">{{ $barge->berths() + 1 }} {{ $barge->share() > 1.8 ? 'more' : 'less' }}</p>
