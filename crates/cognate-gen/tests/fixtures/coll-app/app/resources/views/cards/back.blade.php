@php
    $edge = 'dotted';
    $scale = $card['ratio'] * 2;
@endphp
<div class="back {{ $edge }}" data-scale="{{ $scale }}">
    <p>{{ $card['note'] }} ({{ $card['ratio'] }}, {{ $card['whole'] }})</p>
    <script>window.labels = {{ Js::from($card['labels'] ?? []) }};</script>
</div>
