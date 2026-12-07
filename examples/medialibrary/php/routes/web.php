<?php

use Illuminate\Http\Request;
use Illuminate\Support\Facades\Auth;
use Illuminate\Support\Facades\Route;

// A minimal login, so the example's tests can log in to the PHP app and then ask the Rust app
// who they are (PhpUser -> POST /_cognate-bridge/auth/user).

Route::get('/login', fn () => response(
    '<form method="post" action="/login">'
    .'<input type="hidden" name="_token" value="'.e(csrf_token()).'">'
    .'<input name="email"><input name="password" type="password"><button>Log in</button>'
    .'</form>'
))->name('login');

Route::post('/login', function (Request $request) {
    $credentials = $request->validate([
        'email' => ['required', 'email'],
        'password' => ['required', 'string'],
    ]);

    if (! Auth::attempt($credentials, $request->boolean('remember'))) {
        return response()->json(['message' => 'These credentials do not match.'], 422);
    }
    $request->session()->regenerate();

    return response()->json(['user' => Auth::id()]);
});

Route::post('/logout', function (Request $request) {
    Auth::logout();
    $request->session()->invalidate();

    return response()->json(['user' => null]);
});

// What the PHP app itself thinks; AuthenticateSession stores the password hash in the session.
Route::get('/whoami', fn () => response()->json(['user' => Auth::id()]))->middleware('auth.session');

// http_forward: routes a PHP package would own (a Filament panel, Livewire, Horizon's dashboard).
// The Rust app forwards /panel and Livewire's endpoints here whole (config/cognate-bridge.php,
// `forward.prefixes`), and they run through the `web` group like any request: session, CSRF, auth.
Route::prefix('panel')->group(function () {
    Route::get('/counter', fn () => view('counter-page'));

    // What PHP sees of the request: the client's address, scheme and host come from the Rust
    // app's signed envelope, never from headers.
    Route::get('/whoami', fn (Request $request) => response()->json([
        'user' => Auth::id(),
        'ip' => $request->ip(),
        'secure' => $request->isSecure(),
        'host' => $request->getHttpHost(),
        'url' => $request->fullUrl(),
        'query' => $request->query('q'),
        'cognate_headers' => array_values(array_filter(array_keys($request->headers->all()), fn ($name) => str_starts_with($name, 'x-cognate'))),
    ]));

    Route::get('/private', fn () => response()->json(['user' => Auth::id()]))->middleware('auth');

    // An outgoing HTTP call: in a differential replay its answer comes from the recording, which
    // the Rust app carries in the signed envelope (`replay.http_fakes`); any other call is a
    // stray one (`upstream.test` resolves nowhere, so a call that reached the network would be a
    // ConnectionException instead).
    Route::get('/upstream', function () {
        try {
            $response = \Illuminate\Support\Facades\Http::get('https://upstream.test/status');
        } catch (\Illuminate\Http\Client\StrayRequestException $e) {
            return response()->json(['stray' => $e->getMessage()], 502);
        } catch (\Illuminate\Http\Client\ConnectionException $e) {
            return response()->json(['network' => $e->getMessage()], 504);
        }

        return response()->json(['status' => $response->status(), 'body' => $response->body()]);
    });

    // The tenant a forwarded request runs in (tenant_context through the envelope).
    Route::get('/tenant', fn () => response()->json(['tenant' => tenant('id')]));

    Route::get('/go', fn () => redirect('/panel/counter')->withCookie(cookie('example_seen', 'yes')));

    Route::get('/cached', function (Request $request) {
        $response = response('cached body')->setEtag('v1');
        $response->isNotModified($request);

        return $response;
    });

    // 32 MiB, streamed: more than the bridge's call limit, so it must not be buffered.
    Route::get('/download', fn () => response()->stream(function (): void {
        $block = str_repeat('cognate-forward-', 4096);
        $left = 32 * 1024 * 1024;
        while ($left > 0) {
            $chunk = substr($block, 0, min(strlen($block), $left));
            echo $chunk;
            $left -= strlen($chunk);
            flush();
        }
    }, 200, ['Content-Type' => 'application/octet-stream', 'Content-Length' => (string) (32 * 1024 * 1024)]));

    // A package event inside a forwarded request: medialibrary makes the thumbnail of a new
    // image at once, its ConversionHasBeenCompletedEvent fires here, and the bridge's listener
    // queues the Rust app's callback (a synchronous one would be re-entry). GET, so the example's
    // tests need no CSRF token for it.
    Route::get('/posts/{post}/image', function (App\Models\Post $post) {
        $path = tempnam(sys_get_temp_dir(), 'cognate-image-').'.png';
        $image = imagecreatetruecolor(64, 48);
        imagefilledrectangle($image, 0, 0, 63, 47, (int) imagecolorallocate($image, 40, 120, 200));
        imagepng($image, $path);
        $media = $post->addMedia($path)->usingFileName('generated.png')->toMediaCollection('images');

        return response()->json(['media' => $media->id, 'thumb' => $media->hasGeneratedConversion('thumb')]);
    });

    // A synchronous callback from inside a forwarded request: refused (re-entry).
    Route::get('/callback-now', function () {
        try {
            Cognate\Bridge\Callback\RustCallback::send('example.ping', ['from' => 'a forwarded request']);
        } catch (Cognate\Bridge\Callback\ReentryRefused $e) {
            return response()->json(['refused' => true], 409);
        }

        return response()->json(['refused' => false]);
    });

    Route::post('/upload', function (Request $request) {
        $file = $request->file('file');
        abort_if($file === null, 422);

        return response()->json([
            'name' => $file->getClientOriginalName(),
            'size' => $file->getSize(),
            'sha256' => hash_file('sha256', (string) $file->getRealPath()),
            'field' => $request->input('field'),
        ]);
    });
});
