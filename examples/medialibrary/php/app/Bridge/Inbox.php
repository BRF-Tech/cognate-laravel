<?php

namespace App\Bridge;

/**
 * The directory both apps share for uploads. The bridge caller is trusted, but a path argument
 * is still confined to this directory: `media.add` must never pick up /etc/passwd or the app's
 * .env because a caller passed it.
 */
final class Inbox
{
    public function directory(): string
    {
        return rtrim((string) config('media-example.inbox'), '/');
    }

    public function resolve(string $path): string
    {
        if ($path === '' || str_starts_with($path, '/') || str_contains($path, '\\') || in_array('..', explode('/', $path), true)) {
            throw new InboxException('The path must be a file name inside the shared inbox.');
        }

        $root = realpath($this->directory());
        $file = realpath($this->directory().'/'.$path);
        if ($root === false || $file === false || ! is_file($file) || ! str_starts_with($file, $root.'/')) {
            throw new InboxException('No such file in the shared inbox.');
        }

        return $file;
    }
}
