<?php

declare(strict_types=1);

namespace Cognate\Audit\Facts;

/**
 * Without PHPStan, inspect Models directories at any depth under app, as well
 * as the conventional module model and entity directories. Only declarations
 * are read here. Artisan's model:show checks the candidates.
 */
final class ModelScanner
{
    /**
     * Walk one component at a time so even links above a Models directory
     * cannot bring in files from another tree.
     *
     * @return \Generator<int, string>
     */
    private static function files(string $dir, bool $inModels = false): \Generator
    {
        if (is_link($dir) || ! is_dir($dir)) {
            return;
        }
        foreach (new \FilesystemIterator($dir) as $entry) {
            $name = $entry->getFilename();
            if ($entry->isLink() || $name === 'vendor') {
                continue;
            }
            if ($entry->isDir()) {
                yield from self::files($entry->getPathname(), $inModels || $name === 'Models');
            } elseif ($inModels && $entry->isFile() && $entry->getExtension() === 'php') {
                yield $entry->getPathname();
            }
        }
    }

    /** @return \Generator<int, string> */
    private static function candidates(string $root): \Generator
    {
        yield from self::files($root.'/app');
        $modules = $root.'/Modules';
        if (is_link($modules) || ! is_dir($modules)) {
            return;
        }
        foreach (new \FilesystemIterator($modules) as $module) {
            if ($module->isLink() || ! $module->isDir() || $module->getFilename() === 'vendor') {
                continue;
            }
            $dir = $module->getPathname();
            yield from self::files($dir.'/app');
            yield from self::files($dir.'/Models', true);
            yield from self::files($dir.'/Entities', true);
        }
    }

    /**
     * @return list<array{class: string, file: string, line: int, abstract: bool}>
     */
    public static function scan(string $root): array
    {
        $models = [];
        foreach (self::candidates($root) as $path) {
            $relative = str_replace('\\', '/', substr($path, strlen($root) + 1));
            foreach (self::classesIn((string) file_get_contents($path)) as $class) {
                $models[$class['class']] = $class + ['file' => $relative];
            }
        }
        ksort($models, SORT_STRING);

        return array_values(array_map(static fn (array $m): array => [
            'class' => $m['class'],
            'file' => $m['file'],
            'line' => $m['line'],
            'abstract' => $m['abstract'],
        ], $models));
    }

    /**
     * Named classes that extend something.
     *
     * @return list<array{class: string, line: int, abstract: bool}>
     */
    private static function classesIn(string $code): array
    {
        $tokens = token_get_all($code);
        $namespace = '';
        $classes = [];
        $count = count($tokens);

        for ($i = 0; $i < $count; $i++) {
            $token = $tokens[$i];
            if (! is_array($token)) {
                continue;
            }
            if ($token[0] === T_NAMESPACE) {
                $namespace = '';
                for ($j = $i + 1; $j < $count && $tokens[$j] !== ';' && $tokens[$j] !== '{'; $j++) {
                    if (is_array($tokens[$j]) && in_array($tokens[$j][0], [T_STRING, T_NAME_QUALIFIED], true)) {
                        $namespace .= $tokens[$j][1];
                    }
                }

                continue;
            }
            if ($token[0] !== T_CLASS) {
                continue;
            }
            $previous = self::previousMeaningful($tokens, $i);
            if ($previous !== null && is_array($previous) && in_array($previous[0], [T_DOUBLE_COLON, T_NEW], true)) {
                continue;
            }
            $abstract = false;
            for ($k = $i - 1; $k >= 0; $k--) {
                if (is_array($tokens[$k]) && in_array($tokens[$k][0], [T_ABSTRACT, T_FINAL, T_READONLY, T_WHITESPACE], true)) {
                    $abstract = $abstract || $tokens[$k][0] === T_ABSTRACT;

                    continue;
                }
                break;
            }
            $name = null;
            $extends = false;
            for ($j = $i + 1; $j < $count && $tokens[$j] !== '{'; $j++) {
                if (is_array($tokens[$j]) && $tokens[$j][0] === T_STRING && $name === null) {
                    $name = $tokens[$j][1];
                }
                if (is_array($tokens[$j]) && $tokens[$j][0] === T_EXTENDS) {
                    $extends = true;
                }
            }
            if ($name !== null && $extends) {
                $classes[] = ['class' => ltrim($namespace.'\\'.$name, '\\'), 'line' => $token[2], 'abstract' => $abstract];
            }
        }

        return $classes;
    }

    /**
     * @param array<int, mixed> $tokens
     */
    private static function previousMeaningful(array $tokens, int $index): mixed
    {
        for ($k = $index - 1; $k >= 0; $k--) {
            if (is_array($tokens[$k]) && in_array($tokens[$k][0], [T_WHITESPACE, T_COMMENT, T_DOC_COMMENT], true)) {
                continue;
            }

            return $tokens[$k];
        }

        return null;
    }
}
