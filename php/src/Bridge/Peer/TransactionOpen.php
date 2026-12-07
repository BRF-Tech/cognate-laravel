<?php

declare(strict_types=1);

namespace Cognate\Bridge\Peer;

use RuntimeException;

/**
 * A package call that touches the host's database (db: read or write) refused before sending,
 * because a transaction is open: the host's work wouldn't see the transaction's rows, nor roll
 * back with it. Renders as 500.
 */
final class TransactionOpen extends RuntimeException
{
    public function __construct(public readonly string $call)
    {
        parent::__construct("`{$call}` touches the host's database, so it isn't sent from inside an open transaction.");
    }
}
