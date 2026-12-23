@props(['name', 'count' => 1, 'lastOne' => false])
<li @if ($lastOne) class="last" @endif>{{ $name }}: {{ $count }}<u>{{ $slot }}</u></li>
