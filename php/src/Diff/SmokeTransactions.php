<?php

declare(strict_types=1);

namespace Cognate\Diff;

use Throwable;

/**
 * A smoke request's writes, rolled back (smoke.php): every database connection the request's
 * application opens runs inside a transaction that is rolled back after the response, so each
 * smoke request runs on the seeded database and leaves it as it was. That is the state the
 * recorder snapshots before the request, and the replay restores it for every request anyway.
 *
 * As Laravel's `RefreshDatabase` does it: the wrapping transaction starts with the connection's
 * events off, and the application's transaction manager (`SmokeTransactionsManager`) ignores
 * it, so the app's own `DB::transaction()` still runs its after-commit callbacks when it commits.
 * A connection the request opens later (a tenant's, when stancl/tenancy initializes one) is
 * wrapped as it is established (`ConnectionEstablished`); a connection the app disconnects mid-
 * request rolls back with the disconnect.
 *
 * PostgreSQL sequences don't roll back: a later request's snapshot holds the sequences as the
 * earlier request moved them, which the replay restores with it.
 */
final class SmokeTransactions
{
    /** @var array<int, object> wrapped connections by object id */
    private array $connections = [];

    /** @var list<string> */
    public array $problems = [];

    private function __construct(private readonly object $manager) {}

    /**
     * Wraps the application's open connections and every one it opens from now on.
     *
     * @param object $app an Illuminate\Foundation\Application
     */
    public static function begin(object $app): self
    {
        $manager = new SmokeTransactionsManager();
        $tx = new self($manager);
        $app->instance('db.transactions', $manager);
        $db = $app->make('db');
        foreach ($db->getConnections() as $connection) {
            $tx->wrap($connection);
        }
        $app->make('events')->listen(\Illuminate\Database\Events\ConnectionEstablished::class, static function ($event) use ($tx): void {
            $tx->wrap($event->connection);
        });
        // The default connection now, so the recorder's snapshot reads inside the transaction.
        try {
            $tx->wrap($db->connection());
        } catch (Throwable $e) {
            $tx->problems[] = 'default connection: '.$e::class.': '.$e->getMessage();
        }

        return $tx;
    }

    /** @param object $connection an Illuminate\Database\Connection */
    public function wrap(object $connection): void
    {
        $id = spl_object_id($connection);
        if (isset($this->connections[$id])) {
            return;
        }
        $this->connections[$id] = $connection;
        $connection->setTransactionManager($this->manager);
        $this->manager->wrap((string) $connection->getName());
        $dispatcher = $connection->getEventDispatcher();
        $connection->unsetEventDispatcher();
        try {
            $connection->beginTransaction();
        } catch (Throwable $e) {
            $this->problems[] = (string) $connection->getName().': '.$e::class.': '.$e->getMessage();
        } finally {
            if ($dispatcher !== null) {
                $connection->setEventDispatcher($dispatcher);
            }
        }
    }

    /** Rolls every wrapped connection back to before the request and disconnects it. */
    public function rollBack(): void
    {
        foreach ($this->connections as $connection) {
            try {
                $dispatcher = $connection->getEventDispatcher();
                $connection->unsetEventDispatcher();
                if ($connection->transactionLevel() > 0) {
                    $connection->rollBack(0);
                }
                if ($dispatcher !== null) {
                    $connection->setEventDispatcher($dispatcher);
                }
                $connection->disconnect();
            } catch (Throwable $e) {
                $this->problems[] = (string) $connection->getName().': rollback: '.$e::class.': '.$e->getMessage();
            }
        }
        $this->connections = [];
    }
}
