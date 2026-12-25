@foreach ($barge->sides() as $side)
<li>{{ $side }}</li>
@endforeach
<p>{{ $barge->marks()['name'] }} {{ count($barge->sides()) }}</p>
<script>const marks = {{ Js::from($barge->marks()) }}; const sides = @json($barge->sides());</script>
