<?php

declare(strict_types=1);

namespace Cognate\Bridge\Http;

use Illuminate\Contracts\Config\Repository as Config;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\File\UploadedFile;

/** The second check, after verification and before entering the application's context. */
final class ForwardGuard
{
    private const FIELDS = 'accept accept-encoding accept-language authorization cache-control content-type cookie dnt origin pragma referer user-agent if-match if-modified-since if-none-match if-range if-unmodified-since range sec-fetch-dest sec-fetch-mode sec-fetch-site sec-fetch-user sec-ch-ua sec-ch-ua-mobile sec-ch-ua-platform access-control-request-headers access-control-request-method x-requested-with x-csrf-token x-xsrf-token x-http-method-override x-socket-id x-livewire x-livewire-navigate x-inertia x-inertia-version x-inertia-partial-component x-inertia-partial-data x-inertia-partial-except x-inertia-reset x-inertia-error-bag x-inertia-infinite-scroll-merge-intent purpose last-event-id';

    /** The methods every PHP app knows. A route list adds the ones its routes name. */
    private const METHODS = ['GET', 'HEAD', 'POST', 'PUT', 'PATCH', 'DELETE', 'OPTIONS'];

    /** The headers that have one value. */
    private const SINGLE = ['host', 'content-type', 'content-length', 'content-encoding', 'authorization', 'if-modified-since',
        'if-range', 'if-unmodified-since', 'origin', 'range', 'referer', 'user-agent'];

    /** The bytes of one part's header lines, with their line breaks and without the empty line. */
    private const PART_HEADERS = 16384;

    /** @var array<string, true> */
    private static array $reported = [];

    /** @var array<string, list<string>>|null */
    private ?array $inferred = null;

    /** @var list<array<string, mixed>> */
    private array $routes = [];

    private bool $missing = false;

    public function __construct(private readonly Config $config)
    {
    }

    public function boot(): void
    {
        if ($this->option('guard', true)) {
            // A list that can't be read stops the app here.
            $this->names('headers');
        }
    }

    private function unrestricted(): bool
    {
        return $this->missing && ! $this->option('raw', '') && ! $this->option('uploads', '');
    }

    /** PHP boots for every request, so this is logged when such a body comes, once a day. */
    private function warnUnlisted(): void
    {
        try {
            $first = cache()->add('cognate-bridge:forward-unlisted', true, 86400);
        } catch (\Throwable) {
            $first = true;
        }
        if ($first) {
            logger()->warning('cognate: no list says which routes take files or raw bodies, so every forwarded route may. Run cognate-facts and generate again, or set COGNATE_BRIDGE_FORWARD_UPLOADS and COGNATE_BRIDGE_FORWARD_RAW.');
        }
    }

    private function option(string $name, mixed $default): mixed
    {
        return $this->config->get('cognate-bridge.forward.'.$name, $default);
    }

    /** @return list<string> */
    private function names(string $setting): array
    {
        $names = $this->option($setting, []);

        if ($this->inferred === null) {
            // The generated configuration has the list itself; the setting can name a file instead.
            $policy = $this->option('policy', '');
            $this->inferred = [];
            $this->missing = ! is_array($policy) && (string) $policy === '';
            if (! $this->missing) {
                if (! is_array($policy)) {
                    $path = (string) $policy;
                    $data = @file_get_contents($path);
                    if (! is_string($data)) {
                        throw new \RuntimeException('The permission list '.$path.' (COGNATE_BRIDGE_FORWARD_POLICY) cannot be read.');
                    }
                    $policy = json_decode($data, true);
                }
                if (! is_array($policy)) {
                    throw new \RuntimeException('The permission list for forwarded requests is not valid.');
                }
                if (! is_array($policy['routes'] ?? [])) {
                    throw new \RuntimeException('Invalid forward routes.');
                }
                foreach ($policy['routes'] ?? [] as $entry) {
                    if (! is_string($entry['id'] ?? null) || ! is_array($entry['methods'] ?? null) || ! is_string($entry['regex'] ?? null)) {
                        throw new \RuntimeException('Invalid forward route.');
                    }
                    foreach (['regex', 'host_regex'] as $field) {
                        if (isset($entry[$field])) {
                            $entry[$field] = "\x01".ForwardedRequests::keyed($entry[$field], (string) $this->config->get('app.key'))."\x01uD";
                            if (@preg_match($entry[$field], '') === false) {
                                throw new \RuntimeException('Invalid forward route pattern.');
                            }
                        }
                    }
                    $this->routes[] = $entry;
                }
                foreach (['headers', 'raw', 'uploads'] as $field) {
                    $entries = $policy[$field] ?? [];
                    if (! is_array($entries) || array_filter($entries, 'is_string') !== $entries) {
                        throw new \RuntimeException('Invalid forward guard policy.');
                    }
                    $this->inferred[$field] = $entries;
                }
            }
        }

        return array_merge($setting === 'headers' ? ($this->inferred['headers'] ?? []) : [], array_map('trim', is_array($names) ? $names : explode(',', (string) $names)));
    }

    /**
     * Whether the route the router takes for the request is one of the setting's. A route whose
     * pattern is only an approximation does not settle it: the ones after it count as well.
     */
    private function matches(string $setting, string $method, string $host, string $encoded, string $scheme): bool
    {
        $host = strtolower((string) preg_replace('/:[0-9]+$/D', '', trim($host)));
        $path = rawurldecode(rtrim($encoded, '/') ?: '/');
        foreach ($this->routes as $route) {
            if (in_array($method, $route['methods'], true) && ($route['scheme'] ?? $scheme) === $scheme
                && preg_match($route['regex'], $path) && (! isset($route['host_regex']) || preg_match($route['host_regex'], $host))) {
                if (in_array($route['id'], $this->inferred[$setting] ?? [], true)) {
                    return true;
                }
                if (! ($route['approx'] ?? false)) {
                    return false;
                }
            }
        }

        return false;
    }

    private function allowed(string $setting, string $method, string $host, string $encoded, ?string $route, string $scheme): bool
    {
        if ($this->unrestricted()) {
            $this->warnUnlisted();

            return true;
        }
        if ($route !== null && in_array($route, $this->inferred[$setting] ?? [], true)) {
            return true;
        }
        // A form sent as a POST can name another method (_method): the routes of those count as well.
        foreach ($method === 'POST' ? ['POST', 'PUT', 'PATCH', 'DELETE'] : [$method] as $verb) {
            if ($this->granted($setting, $verb, $host, rawurldecode($encoded))
                || ($route === null && $this->matches($setting, $verb, $host, $encoded, $scheme))) {
                return true;
            }
        }

        return false;
    }

    private function granted(string $setting, string $method, string $host, string $path): bool
    {
        if ($setting === 'uploads' && $method === 'POST' && in_array($path, [
            '/livewire/upload-file',
            ForwardedRequests::livewirePrefix((string) $this->config->get('app.key')).'/upload-file',
        ], true)) {
            return true;
        }
        foreach ($this->names($setting) as $rule) {
            if (! str_starts_with($rule, $method.' ')) {
                continue;
            }
            $target = substr($rule, strlen($method) + 1);
            $at = strpos($target, '/');
            if ($at === false || ($at && strcasecmp(substr($target, 0, $at), $host) !== 0)) {
                continue;
            }
            // A route's path and the same path with a slash at the end are one route.
            $parts = explode('/', trim(substr($target, $at), '/'));
            $actual = explode('/', trim($path, '/'));
            if (count($parts) !== count($actual)) {
                continue;
            }
            foreach ($parts as $i => $part) {
                if ($part !== $actual[$i] && ! ($actual[$i] !== '' && str_starts_with($part, '{') && str_ends_with($part, '}'))) {
                    continue 2;
                }
            }

            return true;
        }

        return false;
    }

    /** @return array{int, string}|null */
    public function check(Request $request, string $target, string $host, int $length, ?string $route, string $scheme): ?array
    {
        if (! $this->option('guard', true)) {
            return null;
        }
        $encoded = explode('?', $target, 2)[0];
        $path = rawurldecode($encoded);
        if (preg_match('/%(?![a-fA-F0-9]{2})/', $encoded) || preg_match('//u', $path) !== 1 || str_contains($path, "\0") || str_ends_with(strtolower($path), '.php')) {
            return [400, 'path'];
        }
        $allow = array_merge(explode(' ', self::FIELDS), array_map('strtolower', $this->names('headers')));
        if (! in_array($request->getRealMethod(), array_merge(self::METHODS, ...array_column($this->routes, 'methods')), true)) {
            return [405, 'method'];
        }
        $connection = array_map('trim', explode(',', strtolower((string) $request->headers->get('connection'))));
        if (array_intersect($connection, ['content-type', 'content-length', 'content-encoding'])) {
            return [400, 'connection_framing'];
        }
        foreach ($request->headers->all() as $name => $values) {
            $name = strtolower((string) $name);
            if (strlen($name) > 128 || ! preg_match("/^[a-z0-9!#$%&'*+.^_".chr(96)."|~-]+$/D", $name)) {
                return [400, 'header_name'];
            }
            if (in_array($name, self::SINGLE, true) && count($values) > 1) {
                return [400, 'duplicate_header'];
            }
            if (str_starts_with($name, 'x-cognate-bridge-')) {
                // Internal envelope fields have their own limits and never enter the rebuilt request.
                continue;
            }
            foreach ($values as $value) {
                if (strlen((string) $value) > 8192 || preg_match('/[\x00-\x1f\x7f]/', (string) $value)) {
                    return [400, 'header_value'];
                }
            }
            if (in_array($name, ['host', 'content-length', 'content-encoding'], true)) {
                continue;
            }
            $reserved = str_starts_with($name, 'x-cognate-') || str_starts_with($name, 'x-forwarded-')
                || strpbrk($name, '._') !== false || in_array($name, $connection, true)
                || in_array($name, ['forwarded', 'x-real-ip', 'x-client-ip', 'true-client-ip', 'cf-connecting-ip', 'connection',
                    'proxy-connection', 'proxy-authorization', 'proxy-authenticate', 'keep-alive', 'expect', 'te', 'trailer', 'upgrade', 'transfer-encoding'], true);
            if (! $reserved && in_array($name, $allow, true)) {
                continue;
            }
            $request->headers->remove($name);
            $request->server->remove('HTTP_'.strtoupper(str_replace('-', '_', $name)));
            if (! $reserved && count(self::$reported) < 1024 && ! isset(self::$reported[$name])) {
                self::$reported[$name] = true;
                logger()->warning('PHP forward header dropped', ['name' => $name]);
            }
        }

        $declared = $request->headers->get('content-length');
        if ($declared !== null && ! ctype_digit($declared)) {
            return [400, 'length'];
        }
        $method = $request->getRealMethod();
        $files = $request->files->all();
        if ($length === 0 && $files === []) {
            return null;
        }
        if (in_array($method, ['GET', 'HEAD', 'OPTIONS', 'TRACE'], true)) {
            return [400, 'method_body'];
        }
        if (strtolower((string) $request->headers->get('content-encoding', 'identity')) !== 'identity') {
            return [415, 'content_encoding'];
        }
        $type = (string) $request->headers->get('content-type');
        [$media, $parameters] = self::media($type) ?? [null, []];
        if ($media === null) {
            return [400, 'media_parameters'];
        }
        $limit = (int) $this->option('form_max_body', 2097152);
        $limit = $limit > 0 ? $limit : 2097152;
        if ($media === 'multipart/form-data' || $files !== []) {
            $allowed = $this->allowed('uploads', $method, $host, $encoded, $route, $scheme);
            if ($media !== 'multipart/form-data' && $length > 0) {
                return [400, 'upload_media'];
            }
            $boundary = self::boundary($type, $parameters);
            if ($media === 'multipart/form-data' && $boundary === null) {
                return [400, 'boundary'];
            }
            // Normal PHP POST uploads are already parsed. Never read those files into memory.
            $hasFile = false;
            foreach (new \RecursiveIteratorIterator(new \RecursiveArrayIterator($files, \RecursiveArrayIterator::CHILD_ARRAYS_ONLY)) as $file) {
                if ($file instanceof UploadedFile && $file->getError() !== UPLOAD_ERR_NO_FILE) {
                    $hasFile = true;
                }
            }
            if (! $hasFile && $request->request->count() === 0 && $boundary !== null) {
                // No field and no file. Either PHP left the body to be read (another method than POST), or
                // it read the body and kept nothing of it: a file nobody chose, a name nested too deep. A
                // body it has read is empty here, and the sender checked it.
                $stream = $request->getContent(true);
                $first = fgets($stream, 8193);
                if ($first !== false) {
                    $hasFile = self::scan($stream, $boundary, $first);
                } elseif ($method !== 'POST') {
                    return [400, 'length'];
                }
                if ($hasFile === null) {
                    return [400, 'multipart'];
                }
            }
            if ($hasFile && ! $allowed) {
                return [415, 'upload_route'];
            }
            if ($hasFile || $length <= $limit) {
                return null;
            }

            // PHP drops a file whose name it can't use, or that a later field of the same name replaces,
            // and a body it has read is empty here. The sender has seen the file, and has the form limit too.
            return $allowed && $method === 'POST' && fgetc($request->getContent(true)) === false ? null : [413, 'form_limit'];
        }
        $json = $media === 'application/json' || (str_starts_with($media, 'application/') && str_ends_with($media, '+json'));
        if (! $json && $media !== 'application/x-www-form-urlencoded') {
            return $this->allowed('raw', $method, $host, $encoded, $route, $scheme) ? null : [415, 'media_type'];
        }
        if (strcasecmp($parameters['charset'] ?? 'utf-8', 'utf-8') !== 0) {
            return [415, 'charset'];
        }
        if ($length > $limit && ($this->unrestricted() || ! $this->allowed('raw', $method, $host, $encoded, $route, $scheme))) {
            return [413, 'body_limit'];
        }
        $bytes = $request->getContent();
        if (strlen($bytes) !== $length) {
            return [400, 'length'];
        }
        if ($json) {
            $depth = (int) $this->option('json_depth', 64);

            return json_validate($bytes, $depth > 0 ? min($depth, 2147483645) + 1 : 65) ? null : [400, 'json'];
        }
        $decoded = urldecode($bytes);

        return preg_match('/%(?![a-fA-F0-9]{2})/', $bytes) || str_contains($decoded, "\0") || preg_match('//u', $decoded) !== 1
            ? [400, 'form'] : null;
    }

    /**
     * A header's value before its parameters, in lower case, and the parameters, each at most once.
     * Quoted text is read as PHP's own multipart parser reads it: a backslash escapes a quote and
     * nothing else. That parser also takes `'` for a quote, so $apostrophe says whether plain text may
     * have one.
     *
     * @return array{string, array<string, string>}|null
     */
    private static function parameters(string $text, bool $apostrophe): ?array
    {
        [$first, $rest] = explode(';', $text, 2) + [1 => ''];
        $found = [];
        while (($rest = ltrim($rest, " \t")) !== '') {
            if (! preg_match('/^([A-Za-z0-9!#$%&\'*+.^_`|~-]+)=(?:"((?:\\\\"|[^"\\\\]++|\\\\)*+)"|([^ \t;]+))[ \t]*(?:;|$)/D', $rest, $match, PREG_UNMATCHED_AS_NULL)) {
                return null;
            }
            $key = strtolower($match[1]);
            $plain = $match[3];
            if (isset($found[$key]) || ($plain !== null && (strpbrk($plain, '",\\') !== false
                || (! $apostrophe && $key !== 'filename*' && str_contains($plain, "'"))))) {
                return null;
            }
            $found[$key] = $plain ?? str_replace('\\"', '"', (string) $match[2]);
            $rest = substr($rest, strlen($match[0]));
        }

        return [strtolower(trim($first, " \t")), $found];
    }

    /**
     * The media type and its parameters. No type at all is an empty one.
     *
     * @return array{string, array<string, string>}|null
     */
    private static function media(string $type): ?array
    {
        $parsed = preg_match('/[^\x20-\x7e]/', $type) ? null : self::parameters($type, true);
        if ($parsed === null) {
            return null;
        }
        $token = '[a-z0-9!#$%&\'*+.^_`|~-]+';

        return $parsed === ['', []] || preg_match("\x01^{$token}/{$token}$\x01D", $parsed[0]) ? $parsed : null;
    }

    /**
     * The boundary of a multipart body. PHP takes the first `boundary` anywhere in the header for the
     * parameter's name.
     *
     * @param  array<string, string>  $parameters
     */
    private static function boundary(string $type, array $parameters): ?string
    {
        return preg_match('/^(?:(?!boundary).)*;[ \t]*boundary=/i', $type)
            && preg_match('#^[A-Za-z0-9\'()+_,./:=? -]{0,69}[A-Za-z0-9\'()+_,./:=?-]$#D', $parameters['boundary'] ?? '')
            ? $parameters['boundary'] : null;
    }

    /**
     * Whether the body has a file, or null when it isn't well formed: the senders' own check, on a body
     * PHP left to be read.
     *
     * @param  resource  $stream
     * @param  string  $line  what was read of the first line
     */
    private static function scan($stream, string $boundary, string $line): ?bool
    {
        $delimiter = '--'.$boundary;
        $any = false;
        $part = null;
        $start = true;
        for (; $line !== false; $line = fgets($stream, 8193)) {
            $isDelimiter = $start && str_starts_with($line, $delimiter);
            $start = str_ends_with($line, "\n");
            if (! $isDelimiter) {
                if ($part === null) {
                    // Only line breaks may come before the first part.
                    if (trim($line, "\r\n") === '') {
                        continue;
                    }

                    return null;
                }
                $size += strlen($line);
                $tail = substr($tail.$line, -2);

                continue;
            }
            if ($part !== null) {
                if ($tail !== "\r\n") {
                    return null;
                }
                $any = $any || $part === 'named' || ($part === 'unnamed' && $size > 2);
            }
            $rest = substr($line, strlen($delimiter));
            if ($rest === '--' || $rest === "--\r\n") {
                // Only line breaks may follow.
                while (($line = fgets($stream, 8193)) !== false) {
                    if (trim($line, "\r\n") !== '') {
                        return null;
                    }
                }

                return $any;
            }
            if ($rest !== "\r\n" || ($part = self::part($stream)) === null) {
                return null;
            }
            $size = 0;
            $tail = '';
        }

        return null;
    }

    /**
     * Reads the headers of a part.
     *
     * @param  resource  $stream
     * @return 'field'|'unnamed'|'named'|null a field, a file without a name, a file, or not well formed
     */
    private static function part($stream): ?string
    {
        $left = self::PART_HEADERS;
        $part = null;
        while (($line = fgets($stream, $left + 3)) !== "\r\n") {
            if ($line === false || ! str_ends_with($line, "\r\n") || ($left -= strlen($line)) < 0) {
                return null;
            }
            $line = substr($line, 0, -2);
            if (strpbrk($line, "\r\0") !== false || ! preg_match('/^([A-Za-z0-9!#$%&\'*+.^_`|~-]+):(.*)$/Dsu', $line, $match)) {
                return null;
            }
            if (strcasecmp($match[1], 'content-disposition') !== 0) {
                continue;
            }
            [$kind, $parameters] = self::parameters($match[2], false) ?? ['', []];
            if ($part !== null || $kind !== 'form-data' || ($parameters['name'] ?? '') === '') {
                return null;
            }
            $names = array_intersect_key($parameters, ['filename' => true, 'filename*' => true]);
            $part = $names === [] ? 'field' : (implode('', $names) === '' ? 'unnamed' : 'named');
        }

        return $part;
    }
}
