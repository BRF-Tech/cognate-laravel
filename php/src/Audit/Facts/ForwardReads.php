<?php

declare(strict_types=1);

namespace Cognate\Audit\Facts;

use Closure;
use PhpToken;
use ReflectionFunction;
use ReflectionFunctionAbstract;
use ReflectionMethod;
use Throwable;

/** Read declarations, never invoke a handler or include a file being inspected. */
final class ForwardReads
{
    /** @var array<string, list<string>> */
    private array $lines = [];

    /**
     * @return array{headers: list<string>, raw: bool, upload: bool, warn: bool}
     */
    public static function inspect(string $source): array
    {
        $tokens = [];
        foreach (PhpToken::tokenize('<?php '.$source) as $token) {
            if (! $token->is([T_OPEN_TAG, T_WHITESPACE, T_COMMENT, T_DOC_COMMENT])) {
                $tokens[] = $token;
            }
        }
        $headers = [];
        $raw = $upload = $warn = false;
        foreach ($tokens as $i => $token) {
            $name = strtolower($token->text);
            if ($token->id === T_CONSTANT_ENCAPSED_STRING && strtolower(substr($token->text, 1, -1)) === 'php://input'
                && ($tokens[$i - 1]->text ?? '') === '('
                && in_array(strtolower(ltrim($tokens[$i - 2]->text ?? '', '\\')), ['file_get_contents', 'fopen'], true)) {
                $raw = true;
            }
            if (! in_array($tokens[$i - 1]->text ?? '', ['->', '?->', '::'], true) || ($tokens[$i + 1]->text ?? '') !== '(') {
                continue;
            }
            $base = strtolower($tokens[$i - 2]->text ?? '');
            $bag = $base === 'headers' && in_array($name, ['get', 'has', 'all'], true);
            if ($bag || in_array($name, ['header', 'hasheader'], true)) {
                $arg = $tokens[$i + 2] ?? null;
                if ($arg?->id === T_CONSTANT_ENCAPSED_STRING
                    && in_array($tokens[$i + 3]->text ?? '', [')', ','], true)
                    && preg_match('/^[a-z0-9-]+$/iD', substr($arg->text, 1, -1))) {
                    $headers[strtolower(substr($arg->text, 1, -1))] = true;
                } else {
                    $warn = true;
                }
            }
            $request = in_array($base, ['$request', '$req', '$r', 'request'], true)
                || ($base === ')' && strtolower($tokens[$i - 4]->text ?? '') === 'request');
            if ($request && $name === 'getcontent') {
                $raw = true;
            }
            if ($request && in_array($name, ['file', 'hasfile', 'allfiles'], true)) {
                $upload = true;
            }
            if ($request && $token->id === T_VARIABLE) {
                $warn = true;
            }
        }
        $headers = array_map('strval', array_keys($headers));
        sort($headers);

        return compact('headers', 'raw', 'upload', 'warn');
    }

    /** @return array<string, mixed> */
    public function action(mixed $action, array $middleware = []): array
    {
        try {
            if ($action instanceof Closure) {
                $reflection = new ReflectionFunction($action);
            } elseif (is_string($action)) {
                [$class, $method] = array_pad(explode('@', $action, 2), 2, '__invoke');
                $reflection = new ReflectionMethod($class, $method);
            } else {
                return [];
            }
            $value = self::inspect($this->source($reflection));
            // A package can check signatures in a helper or in route middleware.
            // Header reads are global, but never promote a whole class to raw.
            if ($reflection instanceof ReflectionMethod && is_string($path = $reflection->getFileName())) {
                $this->mergeNames($value, $path);
            }
            foreach ($middleware as $entry) {
                $class = explode(':', $entry, 2)[0];
                if (str_starts_with($class, 'Illuminate\\') || ! class_exists($class)) {
                    continue;
                }
                $path = (new \ReflectionClass($class))->getFileName();
                if (is_string($path)) {
                    $this->mergeNames($value, $path);
                }
            }

            return array_filter($value);
        } catch (Throwable) {
            return [];
        }
    }

    /** @var array<string, array<string, mixed>> */
    private array $files = [];

    /** @param array<string, mixed> $reads */
    private function mergeNames(array &$reads, string $path): void
    {
        if (! is_file($path)) {
            return;
        }
        $other = $this->files[$path] ??= self::inspect((string) file_get_contents($path));
        $reads['headers'] = array_values(array_unique(array_merge($reads['headers'], $other['headers'])));
        $reads['warn'] = $reads['warn'] || $other['warn'];
    }

    private function source(ReflectionFunctionAbstract $reflection): string
    {
        $path = $reflection->getFileName();
        if (! is_string($path) || ! is_file($path)) {
            return '';
        }
        $start = (int) $reflection->getStartLine();
        $end = (int) $reflection->getEndLine();
        $this->lines[$path] ??= file($path) ?: [];

        return implode('', array_slice($this->lines[$path], $start - 1, $end - $start + 1));
    }

    /**
     * @param list<object> $routes
     * @return array<string, list<string>>|null
     */
    public static function policy(array $routes): ?array
    {
        $result = [];
        foreach ($routes as $route) {
            $reads = $route->forward_reads ?? null;
            if (! is_object($reads)) {
                continue;
            }
            foreach ($reads->headers ?? [] as $header) {
                $result['headers'][] = $header;
            }
            $path = ($route->domain ?? '').'/'.ltrim($route->uri, '/');
            foreach ($route->methods as $method) {
                $id = $method.' '.$path;
                if ($reads->warn ?? false) {
                    $result['warnings'][] = 'Dynamic request read on '.$id.' needs an explicit forward setting.';
                }
                if (in_array($method, ['GET', 'HEAD', 'OPTIONS', 'TRACE'], true)) {
                    continue;
                }
                foreach (['raw' => 'raw', 'uploads' => 'upload'] as $key => $flag) {
                    if ($reads->{$flag} ?? false) {
                        $result[$key][] = $id;
                    }
                }
            }
        }
        foreach ($result as $key => $values) {
            $unique = array_values(array_unique($values));
            sort($unique);
            $result[$key] = $unique;
        }
        ksort($result);

        return $result ?: null;
    }
}
