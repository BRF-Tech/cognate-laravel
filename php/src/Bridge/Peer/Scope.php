<?php

declare(strict_types=1);

namespace Cognate\Bridge\Peer;

use Closure;
use Cognate\Bridge\BridgeException;

/**
 * The scope of the bridge call PHP is serving, when its caller sent one (docs/bridge-peers.md,
 * "Call chains"): the apps already waiting on it, PHP last, and its deadline. A package call PHP
 * makes inside it (PeerClient) carries the chain and the smaller deadline on, and is refused when
 * it would go to an app already in the chain.
 *
 * A stack rather than one value, and always left in `finally`: under Octane and FrankenPHP's
 * worker mode the static outlives the request.
 */
final class Scope
{
    /** PHP's name in a call's chain. */
    public const NAME = 'php';

    /** An app's name in a chain: lowercase words of letters and digits joined by `-` or `_`. */
    private const APP_NAME = '/^[a-z][a-z0-9]*(?:[-_][a-z0-9]+)*$/';

    /** @var list<array{chain: list<string>, deadline: int|null}> */
    private static array $stack = [];

    /**
     * Reads a call's `scope` (`{deadline?, chain?}`) and refuses what PHP mustn't serve: a
     * deadline already passed (504 deadline_exceeded), and a chain that names PHP, which waits on
     * this very call (508 peer_loop).
     *
     * @return array{chain: list<string>, deadline: int|null}|null the scope inside the call (PHP last)
     */
    public static function accept(mixed $scope, ?int $nowMs = null): ?array
    {
        if ($scope === null) {
            return null;
        }
        $invalid = BridgeException::badRequest('`scope` must be an object with a `deadline` (Unix milliseconds) and a `chain` of app names.');
        if (! is_array($scope) || ($scope !== [] && array_is_list($scope))) {
            throw $invalid;
        }
        $deadline = null;
        $chain = [];
        foreach ($scope as $key => $value) {
            if ($key === 'deadline' && is_int($value) && $value > 0) {
                $deadline = $value;
            } elseif ($key === 'chain' && is_array($value) && array_is_list($value) && count($value) <= 16) {
                foreach ($value as $name) {
                    if (! is_string($name) || preg_match(self::APP_NAME, $name) !== 1) {
                        throw $invalid;
                    }
                    $chain[] = $name;
                }
            } else {
                throw $invalid;
            }
        }
        if (in_array(self::NAME, $chain, true)) {
            throw new BridgeException(508, 'peer_loop', 'PHP is already waiting on this call: refused, a loop could deadlock.');
        }
        if ($deadline !== null && $deadline <= ($nowMs ?? self::nowMs())) {
            throw new BridgeException(504, 'deadline_exceeded', 'The call\'s deadline passed before PHP could run it.');
        }
        $chain[] = self::NAME;

        return ['chain' => $chain, 'deadline' => $deadline];
    }

    /**
     * Runs `$run` inside `$scope` (as accept() returned it); nothing when it is null.
     *
     * @template T
     *
     * @param  array{chain: list<string>, deadline: int|null}|null  $scope
     * @param  Closure(): T  $run
     * @return T
     */
    public static function run(?array $scope, Closure $run): mixed
    {
        if ($scope === null) {
            return $run();
        }
        self::$stack[] = $scope;
        try {
            return $run();
        } finally {
            array_pop(self::$stack);
        }
    }

    /**
     * The scope of the call PHP is serving, or null outside one.
     *
     * @return array{chain: list<string>, deadline: int|null}|null
     */
    public static function current(): ?array
    {
        return self::$stack === [] ? null : self::$stack[array_key_last(self::$stack)];
    }

    public static function nowMs(): int
    {
        return (int) floor(microtime(true) * 1000);
    }
}
