<?php

namespace App\Bridge;

use Illuminate\Http\UploadedFile;
use Cognate\Bridge\Download;
use Cognate\Bridge\Expose;
use Cognate\Bridge\Callback\RustCallback;

/**
 * Files in both directions: an upload the Rust app sends with the call (multipart, checked
 * against its signed size and SHA-256), and files PHP produces (a Download: bytes, signed).
 */
#[Expose('files')]
final class FilesService
{
    /**
     * Describe an uploaded file, as PHP sees it.
     */
    #[Expose]
    public function inspect(UploadedFile $file, string $label = ''): FileInfo
    {
        return new FileInfo(
            name: $file->getClientOriginalName(),
            type: (string) $file->getClientMimeType(),
            size: (int) $file->getSize(),
            sha256: (string) hash_file('sha256', (string) $file->getRealPath()),
            label: $label,
        );
    }

    /**
     * A text file of these lines, as a download.
     *
     * @param  list<string>  $lines
     */
    #[Expose(idempotent: true)]
    public function export(string $name, array $lines): Download
    {
        return Download::fromString(implode("\n", $lines)."\n", $name, 'text/plain');
    }

    /**
     * A CSV a streamed response writes (response()->streamDownload), as a download.
     */
    #[Expose(idempotent: true)]
    public function report(int $rows): Download
    {
        return Download::of(response()->streamDownload(function () use ($rows): void {
            echo "n,square\n";
            for ($n = 1; $n <= $rows; $n++) {
                echo $n.','.($n * $n)."\n";
            }
        }, 'squares.csv', ['Content-Type' => 'text/csv']));
    }

    /**
     * Calls the Rust app back synchronously from inside this call: refused (re-entry).
     */
    #[Expose]
    public function callBack(): void
    {
        RustCallback::send('example.ping', ['from' => 'inside a call']);
    }
}
