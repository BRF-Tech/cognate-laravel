<?php

namespace App\Http\Controllers;

use App\Services\Arguments;

// An argument changes what PHP answers: a header, a status, a depth, a default. A target gives
// PHP's answer or a 501, never the answer without the argument.
class ArgumentController extends Controller
{
    public function __construct(private readonly Arguments $arguments) {}

    public function present()
    {
        return response()->json(['value' => $this->arguments->present()]);
    }

    public function absent()
    {
        return response()->json(['value' => $this->arguments->absent()]);
    }

    public function absentAlone()
    {
        return response()->json(['value' => $this->arguments->absentAlone()]);
    }

    public function absentFile()
    {
        return response()->json(['value' => $this->arguments->absentFile()]);
    }

    public function under()
    {
        return response()->json(['value' => $this->arguments->under()]);
    }

    public function nothing()
    {
        return response()->json(['value' => $this->arguments->nothing()]);
    }

    public function item()
    {
        return response()->json(['value' => $this->arguments->item()]);
    }

    public function pastItems()
    {
        return response()->json(['value' => $this->arguments->pastItems()]);
    }

    public function items()
    {
        return response()->json(['value' => $this->arguments->items()]);
    }

    public function branch()
    {
        return response()->json(['value' => $this->arguments->branch()]);
    }

    public function computed()
    {
        return response()->json(['value' => $this->arguments->computed()]);
    }

    public function named()
    {
        return response()->json(['value' => $this->arguments->named()]);
    }

    public function fromEnv()
    {
        return response()->json(['value' => $this->arguments->fromEnv()]);
    }

    public function count()
    {
        return response()->json(['value' => $this->arguments->count()]);
    }

    public function countDeep()
    {
        return response()->json(['value' => $this->arguments->countDeep()]);
    }

    public function sizeDeep()
    {
        return response()->json(['value' => $this->arguments->sizeDeep()]);
    }

    public function encode()
    {
        return response()->json(['value' => $this->arguments->encode()]);
    }

    public function encodeDepth()
    {
        return response()->json(['value' => $this->arguments->encodeDepth()]);
    }

    public function decode()
    {
        return response()->json(['value' => $this->arguments->decode()]);
    }

    public function decodeDepth()
    {
        return response()->json(['value' => $this->arguments->decodeDepth()]);
    }

    public function decodeFlags()
    {
        return response()->json(['value' => $this->arguments->decodeFlags()]);
    }

    public function keys()
    {
        return response()->json(['value' => $this->arguments->keys()]);
    }

    public function flags()
    {
        return response()->json(['value' => $this->arguments->flags()]);
    }

    public function plainResponse()
    {
        return response('ok', 201);
    }

    public function headersResponse()
    {
        return response('ok', 201, ['X-Probe' => 'yes']);
    }

    public function listedResponse()
    {
        return response(['a' => 1], 202, ['X-Probe' => 'yes']);
    }

    public function reorderedResponse()
    {
        return response(status: 201, content: 'ok');
    }

    public function jsonResponse()
    {
        return response()->json(['a' => 1], 201);
    }

    public function jsonHeadersResponse()
    {
        return response()->json(['a' => 1], 201, ['X-Probe' => 'yes']);
    }

    public function jsonOptionsResponse()
    {
        return response()->json(['a' => '/'], 200, [], JSON_UNESCAPED_SLASHES);
    }

    public function jsonReorderedResponse()
    {
        return response()->json(status: 201, data: ['a' => 1]);
    }

    public function emptyResponse()
    {
        return response()->noContent();
    }

    public function emptyStatusResponse()
    {
        return response()->noContent(202);
    }

    public function emptyHeadersResponse()
    {
        return response()->noContent(204, ['X-Probe' => 'yes']);
    }

    public function awayResponse()
    {
        return redirect('/there', 303);
    }

    public function awayHeadersResponse()
    {
        return redirect('/there', 303, ['X-Probe' => 'yes']);
    }

    public function awaySecureResponse()
    {
        return redirect('/there', 302, [], true);
    }

    public function toHeadersResponse()
    {
        return redirect()->to('/there', 302, ['X-Probe' => 'yes']);
    }

    public function pageResponse()
    {
        return view('arguments', ['name' => 'a']);
    }

    public function pageMergedResponse()
    {
        return view('arguments', ['name' => 'a'], ['name' => 'b']);
    }
}
