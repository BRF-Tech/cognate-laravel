<?php

declare(strict_types=1);

namespace Cognate\Diff;

use Illuminate\Database\DatabaseTransactionsManager;

/**
 * The transaction manager of a smoke request's application (SmokeTransactions): Laravel's, except
 * that the transaction smoke.php wraps each connection in (level 1 of a wrapped connection) isn't
 * one the app's callbacks wait for. `DB::afterCommit()` and an after-commit job run when the
 * app's own outermost transaction commits, as they would without the wrapper; outside any
 * transaction of the app's, they run at once. Laravel's testing manager does the same for
 * `RefreshDatabase` with a fixed list of connections; here a connection joins when it opens.
 *
 * Only loaded in an app copy, where Laravel is.
 */
final class SmokeTransactionsManager extends DatabaseTransactionsManager
{
    /** @var array<string, true> */
    private array $wrapped = [];

    public function wrap(string $connection): void
    {
        $this->wrapped[$connection] = true;
    }

    public function callbackApplicableTransactions()
    {
        return $this->pendingTransactions
            ->reject(fn ($transaction): bool => $transaction->level === 1 && isset($this->wrapped[$transaction->connection]))
            ->values();
    }

    public function afterCommitCallbacksShouldBeExecuted($level)
    {
        return $level === 1;
    }
}
