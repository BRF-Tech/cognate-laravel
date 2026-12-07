<?php

declare(strict_types=1);

namespace Cognate\Bridge;

use InvalidArgumentException;
use SplFileInfo;
use Symfony\Component\HttpFoundation\BinaryFileResponse;
use Symfony\Component\HttpFoundation\HeaderUtils;
use Symfony\Component\HttpFoundation\Response;
use Symfony\Component\HttpFoundation\StreamedResponse;

/**
 * A binary result: a file an exposed method produces (an Excel export, a PDF, a resized image).
 * JSON can't carry bytes, so a method declared to return a Download answers with the bytes
 * themselves, signed (see Responder::download), and the Rust client gets them as a stream.
 *
 *     #[Expose]
 *     public function export(): Download
 *     {
 *         return Download::of(Excel::download(new UsersExport, 'users.xlsx'));
 *     }
 *
 * `of()` takes what packages return: a string of bytes, a Symfony response (a plain one,
 * a BinaryFileResponse such as `Excel::download()`, a StreamedResponse such as
 * `response()->streamDownload()`), or a file. The name and type come from the response's
 * headers unless given.
 */
final class Download
{
    private function __construct(
        public readonly string $name,
        public readonly string $contentType,
        private readonly ?string $contents,
        private readonly ?string $path,
        private readonly bool $deleteAfter,
    ) {
    }

    public static function fromString(string $contents, string $name, string $contentType = 'application/octet-stream'): self
    {
        return new self(self::safeName($name), $contentType, $contents, null, false);
    }

    public static function fromPath(string $path, ?string $name = null, ?string $contentType = null, bool $deleteAfter = false): self
    {
        if (! is_file($path) || ! is_readable($path)) {
            throw new InvalidArgumentException('The download file does not exist or is not readable.');
        }

        return new self(
            self::safeName($name ?? basename($path)),
            $contentType ?? (self::guessType($path) ?? 'application/octet-stream'),
            null,
            $path,
            $deleteAfter,
        );
    }

    /**
     * A download from whatever a package returned.
     */
    public static function of(mixed $value, ?string $name = null, ?string $contentType = null): self
    {
        if ($value instanceof self) {
            return $value;
        }
        if (is_string($value)) {
            return self::fromString($value, $name ?? 'download', $contentType ?? 'application/octet-stream');
        }
        if ($value instanceof SplFileInfo) {
            return self::fromPath((string) $value->getRealPath(), $name ?? $value->getFilename(), $contentType);
        }
        if ($value instanceof Response) {
            if ($value->getStatusCode() >= 400) {
                throw new InvalidArgumentException('The response to download failed with status '.$value->getStatusCode().'.');
            }
            $name ??= self::nameFromDisposition((string) $value->headers->get('Content-Disposition', ''));
            $type = $contentType ?? self::typeFromHeader($value->headers->get('Content-Type'));
            if ($value instanceof BinaryFileResponse) {
                $file = $value->getFile();

                return self::fromPath((string) $file->getRealPath(), $name ?? $file->getFilename(), $type, self::deletesFileAfterSend($value));
            }
            if ($value instanceof StreamedResponse) {
                $temporary = tempnam(sys_get_temp_dir(), 'cognate-download-');
                if ($temporary === false) {
                    throw new InvalidArgumentException('No temporary file for the streamed download.');
                }
                $handle = fopen($temporary, 'wb');
                ob_start(static function (string $chunk) use ($handle): string {
                    fwrite($handle, $chunk);

                    return '';
                }, 65536);
                try {
                    $value->sendContent();
                } finally {
                    ob_end_flush();
                    fclose($handle);
                }

                return self::fromPath($temporary, $name ?? 'download', $type ?? 'application/octet-stream', true);
            }

            return self::fromString((string) $value->getContent(), $name ?? 'download', $type ?? 'application/octet-stream');
        }

        throw new InvalidArgumentException('A download is made from a string of bytes, a Symfony response or a file, not '.get_debug_type($value).'.');
    }

    public function size(): int
    {
        return $this->contents !== null ? strlen($this->contents) : (int) filesize((string) $this->path);
    }

    public function sha256(): string
    {
        return $this->contents !== null ? hash('sha256', $this->contents) : (string) hash_file('sha256', (string) $this->path);
    }

    /**
     * The bytes, for a response or a test. Reads the file when the download is one.
     */
    public function contents(): string
    {
        return $this->contents ?? (string) file_get_contents((string) $this->path);
    }

    public function path(): ?string
    {
        return $this->path;
    }

    public function deleteAfterSend(): bool
    {
        return $this->deleteAfter;
    }

    private static function safeName(string $name): string
    {
        $name = basename(str_replace('\\', '/', $name));
        $name = (string) preg_replace('/[\x00-\x1F\x7F"]/', '', $name);

        return $name === '' || $name === '.' || $name === '..' ? 'download' : $name;
    }

    private static function nameFromDisposition(string $header): ?string
    {
        if ($header === '') {
            return null;
        }
        $parts = HeaderUtils::combine(HeaderUtils::split($header, ';='));
        $encoded = $parts['filename*'] ?? null;
        if (is_string($encoded) && preg_match("/^[A-Za-z0-9_-]+'[^']*'(.+)$/", $encoded, $match)) {
            return rawurldecode($match[1]);
        }
        $plain = $parts['filename'] ?? null;

        return is_string($plain) && $plain !== '' ? $plain : null;
    }

    private static function typeFromHeader(?string $type): ?string
    {
        return $type === null || $type === '' ? null : $type;
    }

    private static function guessType(string $path): ?string
    {
        if (function_exists('mime_content_type')) {
            $type = @mime_content_type($path);
            if (is_string($type) && $type !== '') {
                return $type;
            }
        }

        return null;
    }

    private static function deletesFileAfterSend(BinaryFileResponse $response): bool
    {
        $property = new \ReflectionProperty(BinaryFileResponse::class, 'deleteFileAfterSend');

        return (bool) $property->getValue($response);
    }
}
