// Package bridge is a Go client of the PHP bridge's protocol, cognate.bridge/1: a Laravel Go
// app calls the methods a Laravel PHP app exposes, asks it who is logged in, writes its
// session, resolves its tenants, and forwards whole requests to the routes a PHP package owns.
//
// The PHP side is Cognate's Composer package (brf-tech/cognate-laravel) as it is; the protocol is
// described in Cognate's docs/bridge.md ("Protocol cognate.bridge/1"), and this client reads the
// same COGNATE_BRIDGE_* variables as Cognate's Rust client:
//
//	env := config.ReadEnv(".")
//	client, err := bridge.New(bridge.ConfigFrom(env), env.String("APP_KEY", ""))
//
//	media, err := client.Call(ctx, "media", "add", map[string]any{
//		"post": bridge.Model("post", 1),
//		"path": "notes.txt",
//	}, nil)
//
// Every request is signed with HMAC-SHA256 under a key derived from APP_KEY, and every
// success answer must carry PHP's signature for the request's nonce: an unsigned or badly
// signed answer is an [*InvalidResponseError], never a result. PHP's own error answers become
// a [*PhpError] with PHP's code, message, status and details.
//
// In a Laravel Go app (go.laravel.com v0.2.0), [Client.ForwardRoutes] registers the forwarded
// prefixes (COGNATE_BRIDGE_FORWARD) as bare routes, so the browser's request reaches PHP as the
// browser sent it, and [UserMiddleware] makes the PHP app's logged-in user the request's user
// through auth.WithUser.
package bridge
