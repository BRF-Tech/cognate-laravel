<p>{{ $skein->code }}</p>
@if ($kind === 1)
<p>{{ __('looms.'.$word) }}</p>
@elseif ($kind === 2)
<p>{!! __('looms.'.$word) !!}</p>
@elseif ($kind === 3)
<p>@lang('looms.'.$word, ['who' => $word])</p>
@elseif ($kind === 4)
<p>{{ 'l & '.trans('looms.'.$word) }}</p>
@elseif ($kind === 5)
<p>{{ trans_choice('looms.'.$word, 2) }}</p>
@elseif ($kind === 6)
<p>@choice('looms.'.$word, 1)</p>
@elseif ($kind === 7)
<p>{{ __('looms.pair') }}</p>
@elseif ($kind === 8)
<p>{!! trans('looms.list') !!}</p>
@else
<p>{{ "w: {$word}" }}</p>
@endif
