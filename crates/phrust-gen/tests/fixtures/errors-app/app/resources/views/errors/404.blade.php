@extends('errors::minimal')

@section('title', __('Not Found'))
@section('code', '404')
@section('message')
    {{ __('Not Found') }}: {{ __('The page you asked for is not here.') }}
@endsection
