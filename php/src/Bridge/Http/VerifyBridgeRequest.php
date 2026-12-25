<?php

declare(strict_types=1);

namespace Cognate\Bridge\Http;

use Closure;
use Illuminate\Contracts\Config\Repository as Config;
use Illuminate\Http\Request;
use Cognate\Bridge\BridgeException;
use Cognate\Bridge\Callback\Reentry;
use Cognate\Bridge\Responder;
use Cognate\Bridge\Signer;
use Symfony\Component\HttpFoundation\Response;

/**
 * Lets a request reach the bridge only when it comes over an allowed transport and carries a
 * valid, fresh signature that hasn't been used before (see Guard).
 *
 * 1. Unsigned: a request without the signature headers gets the same 404 as a path the app
 *    doesn't have, so the bridge doesn't show itself to callers without the key.
 * 2. Transport: by default only Unix-socket peers and loopback addresses, read from the raw
 *    REMOTE_ADDR (never from X-Forwarded-For, which a trusted-proxy setup would let a client
 *    choose). A request carrying forwarding headers came through a proxy and is refused, so a
 *    reverse proxy on loopback can't carry public traffic in. Private networks can be allowed
 *    with CIDRs in `cognate-bridge.allow`. Refused: 403.
 * 3. Size: bodies over `cognate-bridge.max_body` bytes get 413.
 * 4. Signature: X-Cognate-Bridge-Timestamp within `max_skew` seconds, X-Cognate-Bridge-Nonce, and
 *    X-Cognate-Bridge-Signature = HMAC-SHA256 over method, endpoint, timestamp, nonce and the body's
 *    SHA-256 (see Signer). Missing, expired or wrong: 401.
 * 5. Replay: each nonce is accepted once (kept for twice the skew window in the cache store).
 *    A volatile store (`array`, `null`) would make that check useless, so the bridge refuses
 *    to run on one.
 */
final class VerifyBridgeRequest
{
    public function __construct(
        private readonly Config $config,
        private readonly Guard $guard,
    ) {
    }

    public function handle(Request $request, Closure $next): Response
    {
        try {
            $this->guard->requireSigned($request);
            $this->guard->checkTransport($request);
            $endpoint = self::endpoint($request, (string) $this->config->get('cognate-bridge.prefix', '_cognate-bridge'));
            $body = $this->checkSize($request, $endpoint);
            $method = $request->getMethod();
            [$nonce, $key] = $this->guard->verify(
                $request,
                static fn (string $timestamp, string $nonce): string => Signer::requestPayload($method, $endpoint, $timestamp, $nonce, $body),
            );
        } catch (BridgeException $e) {
            return Responder::error($request, $e);
        }

        $request->attributes->set(Responder::NONCE_ATTRIBUTE, $nonce);
        $request->attributes->set(Responder::KEY_ATTRIBUTE, $key);

        // While PHP works for a Rust caller, a synchronous callback to the Rust app is refused
        // (RustCallback::send, re-entry); package events queue theirs.
        Reentry::enter();
        try {
            return $next($request);
        } finally {
            Reentry::leave();
        }
    }

    /**
     * A peer on a Unix socket has no IP address. Kept for code that called it here in v0.1.
     */
    public static function isUnixPeer(string $remote): bool
    {
        return Guard::isUnixPeer($remote);
    }

    /**
     * The signed body, within its limit. A call with files (multipart, `call` only) signs its
     * `call` part; the files count against `cognate-bridge.max_upload` and are checked against the
     * sizes and SHA-256 the signed part gives (Values).
     */
    private function checkSize(Request $request, string $endpoint): string
    {
        $max = (int) $this->config->get('cognate-bridge.max_body', 1048576);
        if ($endpoint === 'session/write') {
            // A refused form's whole input, after the action: as large as a form PHP takes itself.
            $max = max($max, (int) $this->config->get('cognate-bridge.forward.max_body', 64 * 1024 * 1024));
        }
        $declared = $request->headers->get('Content-Length');
        if (BridgeController::isMultipart($request)) {
            if ($endpoint !== 'call') {
                throw BridgeException::badRequest('Only calls carry files.');
            }
            $maxUpload = (int) $this->config->get('cognate-bridge.max_upload', 64 * 1024 * 1024);
            if ($declared !== null && (int) $declared > $max + $maxUpload) {
                throw new BridgeException(413, 'body_too_large', 'The request body is too large.');
            }
            $body = BridgeController::callBody($request);
            if (strlen($body) > $max) {
                throw new BridgeException(413, 'body_too_large', 'The request body is too large.');
            }

            return $body;
        }
        if ($declared !== null && (int) $declared > $max) {
            throw new BridgeException(413, 'body_too_large', 'The request body is too large.');
        }
        $body = (string) $request->getContent();
        if (strlen($body) > $max) {
            throw new BridgeException(413, 'body_too_large', 'The request body is too large.');
        }

        return $body;
    }

    /**
     * The endpoint as signed: the matched route's URI without the bridge prefix, such as
     * `call` or `auth/user`. Taken from the route, not the raw path, so path tricks can't make
     * one endpoint's signature valid for another.
     */
    public static function endpoint(Request $request, string $prefix): string
    {
        $uri = $request->route()?->uri() ?? ltrim($request->getPathInfo(), '/');
        $prefix = trim($prefix, '/');

        return str_starts_with($uri, $prefix.'/') ? substr($uri, strlen($prefix) + 1) : $uri;
    }
}
