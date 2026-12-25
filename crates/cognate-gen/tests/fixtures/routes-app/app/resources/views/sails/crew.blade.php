<p>{{ $barge->aboard() }} of {{ $barge->aboard() }}</p>
@foreach ($barge->crews as $crew)
<li>{{ $crew->name }}</li>
@endforeach
@include('sails.count')
