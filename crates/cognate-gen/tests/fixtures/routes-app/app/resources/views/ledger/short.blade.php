{{-- Blade prints nothing here, and Laravel trims the line that is left. --}}

@forelse ($crews as $crew)
<p>{{ $crew->name }}</p>
@empty
<p>none</p>
@endforelse
{{ $crews->links() }}
<style>@media (max-width: 9px) { p { color: red } }</style>
<p>crew@example.com @example @@if ($crews)</p>
