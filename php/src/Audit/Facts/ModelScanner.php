<?php

declare(strict_types=1);

namespace Cognate\Audit\Facts;

/**
 * Fallback model list when PHPStan didn't run: classes declared in `app/Models`,
 * `Modules/<module>/app/Models`, `Modules/<module>/Models` and `Modules/<module>/Entities`.
 * Only the class declaration is read (tokens), nothing is loaded; `model:show`
 * rejects anything that turns out not to be a model.
 */
final class ModelScanner
{
    private const PATTERNS = ['app/Models', 'Modules/*/app/Models', 'Modules/*/Models', 'Modules/*/Entities'];

    /**
     * @return list<array{class: string, file: string, line: int, abstract: bool}>
     */
    public static function scan(string $root): array
    {
        $models = [];
        foreach (self::PATTERNS as $pattern) {
            foreach (glob($root.'/'.$pattern, GLOB_ONLYDIR) ?: [] as $dir) {
                $iterator = new \RecursiveIteratorIterator(new \RecursiveDirectoryIterator($dir, \FilesystemIterator::SKIP_DOTS));
                foreach ($iterator as $file) {
                    if (! $file->isFile() || $file->getExtension() !== 'php') {
                        continue;
                    }
                    foreach (self::classesIn((string) file_get_contents($file->getPathname())) as $class) {
                        $relative = substr(str_replace('\\', '/', $file->getPathname()), strlen($root) + 1);
                        $models[$class['class']] = $class + ['file' => $relative];
                    }
                }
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
