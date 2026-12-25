<p>{{ $barge->isBare() ? 'no flag' : $barge->flag('red') }}</p>
@if (! $barge->isBare() && $barge->flag('red') === 'red flag')
<p>red</p>
@endif
@if ($barge->id === 7)
<p>{{ $barge->flag('blue') }}</p>
@endif
