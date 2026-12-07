<?php

declare(strict_types=1);

namespace Cognate\Bridge\Connector;

use Illuminate\Routing\Route;
use Cognate\Bridge\BridgeException;
use Cognate\Bridge\Schema\Canonical;
use Cognate\Bridge\Signer;
use stdClass;

/**
 * The connector's signed routing table, `cognate.routes/1` (docs/connector.md): which app owns
 * each route. The PHP app accepts a forward the connector routed only by the table the forward
 * names, and only for a route the table gives PHP, or with a fallback.
 *
 * The digest is `sha256:` and the SHA-256 of the canonical JSON of the table without `digest`
 * and `signature`; the signature is HMAC-SHA256 of `cognate-connector/v1/table\n<digest>` under
 * the key derived from APP_KEY with the same context. APP_PREVIOUS_KEYS verify too. A table is
 * read once per file change in a worker process.
 */
final class RoutingTable
{
    public const FORMAT = 'cognate.routes/1';

    /** @var array<string, array{0: string, 1: self}> path => [file stamp, table] */
    private static array $loaded = [];

    /**
     * @param  array<string, string>  $owners  route ID => owner
     */
    private function __construct(
        public readonly int $version,
        public readonly string $digest,
        private readonly array $owners,
    ) {
    }

    /**
     * Reads and verifies a signed table. Anything wrong with it is `500 bridge_misconfigured`:
     * the connector and this app don't agree on what a forward may be.
     *
     * @param  list<string>  $keys  the table's keys (Signer::keys(.., TABLE_CONTEXT))
     */
    public static function load(string $path, array $keys): self
    {
        clearstatcache(true, $path);
        $stat = @stat($path);
        if ($stat === false) {
            throw self::misconfigured('the routing table (cognate-bridge.connector.table) can\'t be read');
        }
        $stamp = $stat['ino'].':'.$stat['size'].':'.$stat['mtime'];
        if (isset(self::$loaded[$path]) && self::$loaded[$path][0] === $stamp) {
            return self::$loaded[$path][1];
        }
        $raw = @file_get_contents($path);
        if (! is_string($raw)) {
            throw self::misconfigured('the routing table (cognate-bridge.connector.table) can\'t be read');
        }
        $table = self::parse($raw, $keys);
        self::$loaded[$path] = [$stamp, $table];

        return $table;
    }

    /**
     * @param  list<string>  $keys
     */
    public static function parse(string $raw, array $keys): self
    {
        try {
            $document = json_decode($raw, false, 512, JSON_THROW_ON_ERROR);
        } catch (\JsonException) {
            throw self::misconfigured('the routing table isn\'t JSON');
        }
        if (! $document instanceof stdClass || ($document->format ?? null) !== self::FORMAT) {
            throw self::misconfigured('the routing table isn\'t '.self::FORMAT);
        }
        $digest = $document->digest ?? null;
        $signature = $document->signature ?? null;
        if (! is_string($digest) || ! is_string($signature)) {
            throw self::misconfigured('the routing table isn\'t signed');
        }
        $content = clone $document;
        unset($content->digest, $content->signature);
        if (! hash_equals('sha256:'.hash('sha256', Canonical::encode($content)), $digest)) {
            throw self::misconfigured('the routing table\'s digest doesn\'t match its content');
        }
        if (Signer::verify($keys, Signer::tablePayload($digest), strtolower($signature)) === null) {
            throw self::misconfigured('the routing table\'s signature isn\'t valid under APP_KEY');
        }
        $version = $document->version ?? null;
        $routes = $document->routes ?? null;
        if (! is_int($version) || ! is_array($routes)) {
            throw self::misconfigured('the routing table has no version or routes');
        }
        $owners = [];
        foreach ($routes as $route) {
            if (! $route instanceof stdClass || ! is_string($route->id ?? null) || ! is_string($route->owner ?? null)) {
                throw self::misconfigured('the routing table has a route without an ID or an owner');
            }
            // An approximate route's matches come as a fallback, never named.
            $owners[$route->id] = ($route->approx ?? false) === true ? '' : $route->owner;
        }

        return new self($version, $digest, $owners);
    }

    /**
     * The owner of a route ID in this table, or null when the table has no such route.
     */
    public function owner(string $routeId): ?string
    {
        return $this->owners[$routeId] ?? null;
    }

    /**
     * A route's ID in the table: its methods joined by `|`, a space, `//<domain>/` for a domain
     * route, and its URI, as `route:list` prints them (`GET|HEAD notes/{note}`).
     */
    public static function routeId(Route $route): string
    {
        $domain = $route->getDomain();

        return implode('|', $route->methods()).' '.(is_string($domain) && $domain !== '' ? '//'.$domain.'/' : '').$route->uri();
    }

    /**
     * Forgets the tables read (tests).
     */
    public static function flush(): void
    {
        self::$loaded = [];
    }

    private static function misconfigured(string $reason): BridgeException
    {
        return new BridgeException(500, 'bridge_misconfigured', 'The connector\'s routing table can\'t be used: '.$reason.'.');
    }
}
