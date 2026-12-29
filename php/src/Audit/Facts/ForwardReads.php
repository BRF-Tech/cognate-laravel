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
     * @param list<string> $parameters
     * @return array{headers: list<string>, raw: bool, upload: bool, warn: bool, uncertain: bool, dynamicRules: bool}
     */
    public static function inspect(string $source, array $parameters = [], bool $rules = false): array
    {
        $tokens = [];
        foreach (PhpToken::tokenize('<?php '.$source) as $token) {
            if (! $token->is([T_OPEN_TAG, T_WHITESPACE, T_COMMENT, T_DOC_COMMENT])) {
                $tokens[] = $token;
            }
        }
        $headers = [];
        $raw = $upload = $warn = $uncertain = $dynamicRules = false;
        foreach ($tokens as $i => $token) {
            $name = strtolower($token->text);
            if ($token->id === T_CONSTANT_ENCAPSED_STRING && strtolower(substr($token->text, 1, -1)) === 'php://input'
                && ($tokens[$i - 1]->text ?? '') === '('
                && in_array(strtolower(ltrim($tokens[$i - 2]->text ?? '', '\\')), ['file_get_contents', 'fopen'], true)) {
                $raw = true;
            }
            if ($rules && $token->id === T_RETURN) {
                self::fileRules($tokens, $i + 1, 0, $upload, $dynamicRules);
            }
            if (! in_array($tokens[$i - 1]->text ?? '', ['->', '?->', '::'], true) || ($tokens[$i + 1]->text ?? '') !== '(') {
                continue;
            }
            $base = strtolower($tokens[$i - 2]->text ?? '');
            $class = strtolower(substr(strrchr('\\'.$base, '\\'), 1));
            if ((in_array($name, ['validate', 'validatewithbag'], true) || ($class === 'validator' && $name === 'make'))
                && ($tokens[$i + 2]->text ?? '') !== ')') {
                $skip = (int) ($name === 'validatewithbag' || $name === 'make' || $base === '$this');
                self::fileRules($tokens, $i + 2, $skip, $upload, $dynamicRules);
            }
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
            $request = in_array($base, $parameters, true)
                || in_array($base, ['$request', '$req', '$r', 'request'], true)
                || ($base === ')' && strtolower($tokens[$i - 4]->text ?? '') === 'request');
            if ($request && $name === 'getcontent') {
                $raw = true;
            }
            if ($request && in_array($name, ['file', 'hasfile', 'allfiles'], true)) {
                $upload = true;
            }
            if ($request && $token->id === T_VARIABLE) {
                $uncertain = true;
            }
        }
        $headers = array_map('strval', array_keys($headers));
        sort($headers);

        return compact('headers', 'raw', 'upload', 'warn', 'uncertain', 'dynamicRules');
    }

    /** Inspect only the rules argument, never message text, field names or subsequent code.
     * @param list<PhpToken> $tokens
     */
    private static function fileRules(array $tokens, int $start, int $skip, bool &$upload, bool &$dynamic): void
    {
        $depth = 0;
        $literal = false;
        for ($i = $start; isset($tokens[$i]); $i++) {
            $t = $tokens[$i];
            if ($depth === 0 && in_array($t->text, [')', ';', ','], true)) {
                if ($t->text !== ',' || $skip === 0) {
                    break;
                }
                $skip--;

                continue;
            }
            if ($skip === 0) {
                $next = $tokens[$i + 1]->text ?? '';
                if ($t->id === T_CONSTANT_ENCAPSED_STRING && $next !== '=>'
                    && preg_match('/(?:^|\|)(?:file|image|mimes|mimetypes|extensions|dimensions)(?:$|[:|])/iD', substr($t->text, 1, -1))) {
                    $upload = true;
                }
                $class = strtolower(substr(strrchr('\\'.$t->text, '\\'), 1));
                if (($next === '::' && ($class === 'file' || ($class === 'rule' && strtolower($tokens[$i + 2]->text ?? '') === 'file')))
                    || ($class === 'imagefile' && (($tokens[$i - 1]->id ?? null) === T_NEW || $next === '::'))) {
                    $upload = true;
                }
                if ($t->id === T_VARIABLE || $t->id === T_ELLIPSIS || $t->id === T_ENCAPSED_AND_WHITESPACE) {
                    $dynamic = true;
                }
                $literal = $literal || $t->text === '[' || $t->id === T_ARRAY;
            }
            if (in_array($t->text, ['(', '[', '{'], true)) {
                $depth++;
            } elseif (in_array($t->text, [')', ']', '}'], true)) {
                $depth--;
            }
        }
        $dynamic = $dynamic || ! $literal;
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
                return ['uncertain' => true];
            }
            $source = $this->source($reflection);
            if ($source === '') {
                return ['uncertain' => true];
            }
            $parameters = [];
            $requests = [];
            foreach ($reflection->getParameters() as $parameter) {
                $type = $parameter->getType();
                if (! $type instanceof \ReflectionNamedType || $type->isBuiltin()) {
                    continue;
                }
                $class = $type->getName();
                if (! class_exists($class) && str_ends_with($class, 'Request')) {
                    return ['uncertain' => true];
                }
                if (str_ends_with($class, 'Request') || is_a($class, \Illuminate\Http\Request::class, true)) {
                    $parameters[] = '$'.strtolower($parameter->getName());
                    if (method_exists($class, 'rules')) {
                        $requests[] = new ReflectionMethod($class, 'rules');
                    }
                }
            }
            $value = self::inspect($source, $parameters);
            foreach ($requests as $rules) {
                $body = $this->source($rules);
                $found = self::inspect($body, [], true);
                $value['upload'] = $value['upload'] || $found['upload'];
                $value['dynamicRules'] = $value['dynamicRules'] || $found['dynamicRules'] || ! str_contains($body, 'return');
                $value['headers'] = array_merge($value['headers'], $found['headers']);
                $value['warn'] = $value['warn'] || $found['warn'];
            }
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
            return ['uncertain' => true];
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
            $id = implode('|', $route->methods).' '.(isset($route->domain) ? '//'.$route->domain.'/' : '').($route->permission_uri ?? $route->uri);
            if ($reads->warn ?? false) {
                $result['warnings'][] = 'Dynamic header read on '.$id.' needs an explicit forward setting.';
            }
            if (! array_diff($route->methods, ['GET', 'HEAD', 'OPTIONS', 'TRACE'])) {
                continue;
            }
            foreach (['raw' => 'raw', 'uploads' => 'upload'] as $key => $flag) {
                $uncertain = ($reads->uncertain ?? false) || ($flag === 'upload' && ($reads->dynamicRules ?? false));
                if ($reads->{$flag} ?? false) {
                    $result[$key][] = $id;
                } elseif ($uncertain) {
                    $result[$key][] = $id;
                    $result['warnings'][] = $id.' '.$key.' uncertain, permission granted.';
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
