<?php

declare(strict_types=1);

namespace Cognate\Bridge;

use Illuminate\Contracts\Config\Repository as Config;

/**
 * Files the Rust app hands to PHP by name: Rust writes the file into a directory both apps
 * share (`cognate-bridge.inbox`), and an exposed method takes its name. Generated adapters use it
 * for `inbox_file` parameters (an upload that a package method wants as a path).
 *
 * Only a plain file name is accepted (no directory, no leading dot), and the file must be a
 * regular file directly in the inbox. Anything else is `422 invalid_arguments`, so a caller
 * holding the bridge key still can't point a package at another path.
 */
final class Inbox
{
    public function __construct(private readonly Config $config)
    {
    }

    /**
     * The absolute path of the inbox file `$name`.
     */
    public function path(string $name, string $argument = 'file'): string
    {
        $directory = $this->config->get('cognate-bridge.inbox');
        if (! is_string($directory) || $directory === '') {
            throw new BridgeException(500, 'bridge_misconfigured', 'cognate-bridge.inbox is not set, so inbox files are refused.');
        }
        if (! preg_match('/^[A-Za-z0-9_][A-Za-z0-9._-]{0,199}$/', $name)) {
            throw BridgeException::invalidArguments("args.{$argument}: expected a plain file name in the inbox.");
        }

        $root = realpath($directory);
        $path = $root === false ? false : realpath($root.DIRECTORY_SEPARATOR.$name);
        if ($root === false || $path === false || dirname($path) !== $root || ! is_file($path)) {
            throw BridgeException::invalidArguments("args.{$argument}: no such file in the inbox.");
        }

        return $path;
    }
}
