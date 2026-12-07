<?php

declare(strict_types=1);

namespace Cognate\Diff;

/**
 * Turns the body of a request the test client built in memory into the bytes a real HTTP
 * client sends, so a replay over the network reaches the app as the same input.
 *
 * Laravel's test client hands parameters and uploaded files to the kernel as PHP values;
 * nothing was ever encoded. These encoders follow what PHP decodes back:
 *  - form: `http_build_query` bracket notation (`a[b][0]=x`), except that null is sent as an
 *    empty value (PHP's encoder drops it; ConvertEmptyStringsToNull turns '' back into null)
 *    and booleans as "1" / "0";
 *  - multipart: the same names, each file with its client name and MIME type.
 */
final class RequestBody
{
    /**
     * @param array<array-key, mixed> $fields
     */
    public static function formEncode(array $fields): string
    {
        $pairs = [];
        foreach (self::flatten($fields) as [$name, $value]) {
            $pairs[] = rawurlencode($name).'='.rawurlencode(self::scalar($value));
        }

        return implode('&', $pairs);
    }

    /**
     * @param array<array-key, mixed> $fields
     * @param array<array-key, mixed> $files nested arrays of objects with getClientOriginalName(),
     *                                        getClientMimeType() and getRealPath() (UploadedFile)
     * @return array{body: string, content_type: string, files: list<array<string, mixed>>}
     */
    public static function multipart(array $fields, array $files): array
    {
        $parts = [];
        foreach (self::flatten($fields) as [$name, $value]) {
            $parts[] = ['name' => $name, 'value' => self::scalar($value)];
        }
        $meta = [];
        foreach (self::flatten($files) as [$name, $file]) {
            if (! is_object($file) || ! method_exists($file, 'getRealPath')) {
                continue;
            }
            $path = $file->getRealPath();
            $bytes = is_string($path) && is_file($path) ? (string) file_get_contents($path) : '';
            $client = method_exists($file, 'getClientOriginalName') ? (string) $file->getClientOriginalName() : basename((string) $path);
            $mime = method_exists($file, 'getClientMimeType') ? (string) $file->getClientMimeType() : 'application/octet-stream';
            $parts[] = ['name' => $name, 'filename' => $client, 'mime' => $mime !== '' ? $mime : 'application/octet-stream', 'value' => $bytes];
            $meta[] = ['field' => $name, 'name' => $client, 'mime' => $mime, 'size' => strlen($bytes), 'sha256' => hash('sha256', $bytes), 'readable' => is_string($path) && is_file($path)];
        }

        do {
            $boundary = 'cognate-diff-'.bin2hex(random_bytes(12));
            $clash = false;
            foreach ($parts as $part) {
                if (str_contains($part['value'], $boundary)) {
                    $clash = true;
                }
            }
        } while ($clash);

        $body = '';
        foreach ($parts as $part) {
            $body .= '--'.$boundary."\r\n";
            $disposition = 'Content-Disposition: form-data; name="'.self::quoted($part['name']).'"';
            if (isset($part['filename'])) {
                $body .= $disposition.'; filename="'.self::quoted($part['filename'])."\"\r\n";
                $body .= 'Content-Type: '.$part['mime']."\r\n\r\n";
            } else {
                $body .= $disposition."\r\n\r\n";
            }
            $body .= $part['value']."\r\n";
        }
        $body .= '--'.$boundary."--\r\n";

        return ['body' => $body, 'content_type' => 'multipart/form-data; boundary='.$boundary, 'files' => $meta];
    }

    /**
     * Flattens nested arrays into bracket-notation names.
     *
     * @param array<array-key, mixed> $values
     * @return list<array{0: string, 1: mixed}>
     */
    public static function flatten(array $values, string $prefix = ''): array
    {
        $out = [];
        foreach ($values as $key => $value) {
            $name = $prefix === '' ? (string) $key : $prefix.'['.$key.']';
            if (is_array($value)) {
                $out = [...$out, ...self::flatten($value, $name)];
            } else {
                $out[] = [$name, $value];
            }
        }

        return $out;
    }

    private static function scalar(mixed $value): string
    {
        return match (true) {
            $value === null => '',
            $value === true => '1',
            $value === false => '0',
            is_scalar($value) => (string) $value,
            is_object($value) && method_exists($value, '__toString') => (string) $value,
            default => '',
        };
    }

    private static function quoted(string $value): string
    {
        return str_replace(['"', "\r", "\n"], ['%22', '%0D', '%0A'], $value);
    }
}
