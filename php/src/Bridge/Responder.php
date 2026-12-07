<?php

declare(strict_types=1);

namespace Cognate\Bridge;

use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\Response;
use Symfony\Component\HttpFoundation\StreamedResponse;
use Throwable;

/**
 * Builds the bridge's JSON responses, signed when the request was verified.
 *
 * A response to a verified request carries `X-Cognate-Bridge-Signature`, the HMAC of the request's
 * nonce, the status and the body under the key that verified the request. Responses to requests
 * that never passed verification (401, 403, 404 for unknown endpoints) go out unsigned, so an
 * unauthenticated client learns nothing signed.
 */
final class Responder
{
    public const NONCE_ATTRIBUTE = 'cognate.bridge.nonce';

    public const KEY_ATTRIBUTE = 'cognate.bridge.key';

    private const JSON_FLAGS = JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_PRESERVE_ZERO_FRACTION | JSON_THROW_ON_ERROR;

    public static function ok(Request $request, mixed $result, array $headers = []): Response
    {
        return self::json($request, 200, ['ok' => true, 'result' => $result], $headers);
    }

    public static function error(Request $request, BridgeException $error): Response
    {
        return self::json($request, $error->status, ['ok' => false, 'error' => $error->toArray()]);
    }

    /**
     * The response for any exception raised while the bridge handled a request, including the
     * ones thrown before the controller ran (unknown endpoint, wrong method, body too large,
     * maintenance mode). Never includes the exception's message, file or trace.
     */
    public static function fromThrowable(Request $request, Throwable $e): Response
    {
        if ($e instanceof BridgeException) {
            return self::error($request, $e);
        }

        $status = method_exists($e, 'getStatusCode') ? (int) $e->getStatusCode() : 500;
        $error = match (true) {
            $status === 404 => new BridgeException(404, 'not_found', 'The bridge has no such endpoint.'),
            $status === 405 => new BridgeException(405, 'method_not_allowed', 'The endpoint does not accept this HTTP method.'),
            $status === 413 => new BridgeException(413, 'body_too_large', 'The request body is too large.'),
            $status === 503 => new BridgeException(503, 'unavailable', 'The PHP application is unavailable (maintenance mode or overloaded).'),
            $status >= 400 && $status < 500 => new BridgeException($status, 'rejected', 'The PHP application rejected the request.'),
            default => new BridgeException(500, 'internal_error', 'The PHP application failed before the bridge could handle the request.'),
        };

        return self::error($request, $error);
    }

    public static function json(Request $request, int $status, array $payload, array $headers = []): Response
    {
        $body = json_encode($payload, self::JSON_FLAGS);
        $response = new Response($body, $status, $headers + [
            'Content-Type' => 'application/json',
            'Cache-Control' => 'no-store',
        ]);

        $nonce = $request->attributes->get(self::NONCE_ATTRIBUTE);
        $key = $request->attributes->get(self::KEY_ATTRIBUTE);
        if (is_string($nonce) && is_string($key)) {
            $response->headers->set(
                'X-Cognate-Bridge-Signature',
                Signer::sign($key, Signer::responsePayload($nonce, $status, $body)),
            );
        }

        return $response;
    }

    /**
     * A Download's bytes, as the answer to a verified call: `Content-Type:
     * application/octet-stream`, the length, and `X-Cognate-Bridge-Download` (base64url of
     * `{"length", "name", "type"}`), signed over the nonce, the status, that header and the
     * bytes' SHA-256 (Signer::downloadPayload). A file is streamed from disk, never read into
     * memory; one the download owns (a temporary file) is deleted once sent.
     */
    public static function download(Request $request, Download $download): Response
    {
        $nonce = $request->attributes->get(self::NONCE_ATTRIBUTE);
        $key = $request->attributes->get(self::KEY_ATTRIBUTE);
        $size = $download->size();
        $meta = rtrim(strtr(base64_encode(self::encode(['length' => $size, 'name' => $download->name, 'type' => $download->contentType])), '+/', '-_'), '=');
        $headers = [
            'Content-Type' => 'application/octet-stream',
            'Content-Length' => (string) $size,
            'Cache-Control' => 'no-store',
            'X-Cognate-Bridge-Download' => $meta,
        ];
        if (is_string($nonce) && is_string($key)) {
            $headers['X-Cognate-Bridge-Signature'] = Signer::sign($key, Signer::downloadPayload($nonce, 200, $meta, $download->sha256()));
        }

        $path = $download->path();
        if ($path === null) {
            return new Response($download->contents(), 200, $headers);
        }

        return new StreamedResponse(static function () use ($path, $download): void {
            $handle = fopen($path, 'rb');
            try {
                while ($handle !== false && ! feof($handle)) {
                    echo fread($handle, 1 << 16);
                    flush();
                }
            } finally {
                if ($handle !== false) {
                    fclose($handle);
                }
                if ($download->deleteAfterSend()) {
                    @unlink($path);
                }
            }
        }, 200, $headers);
    }

    public static function encode(mixed $value): string
    {
        return json_encode($value, self::JSON_FLAGS);
    }
}
