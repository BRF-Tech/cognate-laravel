<?php

declare(strict_types=1);

namespace Cognate\Bridge\Peer;

use Symfony\Component\HttpKernel\Exception\HttpException;

/**
 * A package call refused because the app it would go to already waits on the call PHP is
 * serving (its scope's chain): the loop could deadlock. Renders as 508.
 */
final class PeerLoop extends HttpException
{
    /**
     * @param  list<string>  $chain
     */
    public function __construct(public readonly string $target, public readonly array $chain)
    {
        parent::__construct(508, "{$target} is already waiting on this call (".implode(' -> ', $chain).'): refused, a loop could deadlock.');
    }
}
