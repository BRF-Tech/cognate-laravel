<?php

declare(strict_types=1);

namespace Cognate\Diff;

use PDO;
use Throwable;

/**
 * A logical snapshot of the app's database, taken right before a recorded request runs.
 *
 * It goes through the connection's own PDO handle, so it sees what the test sees, rows of
 * an open RefreshDatabase transaction included, and no Laravel query event fires (a test
 * that counts queries is not disturbed).
 *
 *  - sqlite: the schema (`sqlite_master` statements) and every table's rows, `sqlite_sequence`
 *    included, so a replayed insert gets the same auto-increment id.
 *  - pgsql (experimental): every table in every non-system schema as `json_agg` rows, the
 *    sequences' last values, and the committed schema as `pg_dump --schema-only` (taken again
 *    only when the column layout changes; needs `pg_dump` on PATH).
 *
 * Other drivers are recorded as unsupported; their requests replay without a database reset.
 */
final class DatabaseSnapshot
{
    /** @var array<string, string> schema fingerprint => ddl hash, per process */
    private static array $pgDdlCache = [];

    /**
     * @param object $connection an Illuminate\Database\Connection
     * @return array<string, mixed>
     */
    public static function capture(object $connection, string $recordDir): array
    {
        $driver = (string) $connection->getDriverName();
        $pdo = $connection->getPdo();

        return match ($driver) {
            'sqlite' => self::sqlite($pdo),
            'pgsql' => self::pgsql($pdo, $connection, $recordDir),
            default => ['driver' => $driver, 'unsupported' => true],
        };
    }

    /**
     * @return array<string, mixed>
     */
    public static function sqlite(PDO $pdo): array
    {
        $ddl = [];
        $statement = $pdo->query("SELECT type, name, tbl_name, sql FROM sqlite_master WHERE sql IS NOT NULL AND name NOT LIKE 'sqlite!_%' ESCAPE '!' ORDER BY CASE type WHEN 'table' THEN 0 WHEN 'index' THEN 1 WHEN 'trigger' THEN 2 ELSE 3 END, rowid");
        foreach ($statement !== false ? $statement->fetchAll(PDO::FETCH_ASSOC) : [] as $row) {
            $ddl[] = ['type' => (string) $row['type'], 'name' => (string) $row['name'], 'table' => (string) $row['tbl_name'], 'sql' => (string) $row['sql']];
        }

        $names = [];
        $statement = $pdo->query("SELECT name FROM sqlite_master WHERE type = 'table' AND (name NOT LIKE 'sqlite!_%' ESCAPE '!' OR name = 'sqlite_sequence') ORDER BY name");
        foreach ($statement !== false ? $statement->fetchAll(PDO::FETCH_COLUMN) : [] as $name) {
            $names[] = (string) $name;
        }

        $tables = [];
        foreach ($names as $name) {
            $quoted = '"'.str_replace('"', '""', $name).'"';
            $columns = [];
            $info = $pdo->query('PRAGMA table_info('.$quoted.')');
            foreach ($info !== false ? $info->fetchAll(PDO::FETCH_ASSOC) : [] as $column) {
                $columns[] = (string) $column['name'];
            }
            $rows = [];
            $select = $pdo->query('SELECT * FROM '.$quoted);
            foreach ($select !== false ? $select->fetchAll(PDO::FETCH_NUM) : [] as $row) {
                // A loop, not array_map(self::value(...), $row): PHP 8.3's function JIT
                // (opcache.jit=1235) segfaults on first-class callables of hot static methods,
                // see Bridge\Schema\Canonical::encode. Recording can run inside a server.
                $values = [];
                foreach ($row as $cell) {
                    $values[] = self::value($cell);
                }
                $rows[] = $values;
            }
            $tables[$name] = ['columns' => $columns, 'rows' => $rows];
        }

        return ['driver' => 'sqlite', 'ddl' => $ddl, 'tables' => $tables];
    }

    /**
     * @return array<string, mixed>
     */
    private static function pgsql(PDO $pdo, object $connection, string $recordDir): array
    {
        $layout = $pdo->query("SELECT c.table_schema, c.table_name, c.column_name, c.data_type FROM information_schema.columns c JOIN information_schema.tables t ON t.table_schema = c.table_schema AND t.table_name = c.table_name WHERE t.table_type = 'BASE TABLE' AND c.table_schema NOT IN ('pg_catalog', 'information_schema') AND c.table_schema NOT LIKE 'pg!_%' ESCAPE '!' ORDER BY 1, 2, c.ordinal_position");
        $tables = [];
        foreach ($layout !== false ? $layout->fetchAll(PDO::FETCH_NUM) : [] as [$schema, $table, $column]) {
            $tables[$schema.'.'.$table]['columns'][] = (string) $column;
        }
        $fingerprint = hash('sha256', (string) json_encode($tables));

        foreach (array_keys($tables) as $qualified) {
            [$schema, $table] = explode('.', $qualified, 2);
            $quoted = self::pgIdent($schema).'.'.self::pgIdent($table);
            $json = $pdo->query('SELECT coalesce(json_agg(t), \'[]\'::json)::text FROM '.$quoted.' AS t');
            $rows = $json !== false ? json_decode((string) $json->fetchColumn(), true) : [];
            $tables[$qualified]['rows'] = is_array($rows) ? $rows : [];
        }

        $sequences = [];
        $statement = $pdo->query("SELECT schemaname, sequencename, last_value FROM pg_sequences WHERE schemaname NOT IN ('pg_catalog', 'information_schema') ORDER BY 1, 2");
        foreach ($statement !== false ? $statement->fetchAll(PDO::FETCH_NUM) : [] as [$schema, $name, $last]) {
            $sequences[$schema.'.'.$name] = $last === null ? null : (int) $last;
        }

        $snapshot = ['driver' => 'pgsql', 'experimental' => true, 'tables' => $tables, 'sequences' => $sequences];
        try {
            $snapshot['ddl'] = self::$pgDdlCache[$fingerprint] ??= self::pgDump($connection, $recordDir);
        } catch (Throwable $e) {
            $snapshot['ddl_error'] = $e->getMessage();
        }

        return $snapshot;
    }

    /**
     * `pg_dump --schema-only` of the connection's database, stored content-addressed under
     * `ddl/`. Returns the file's hash. The password goes through PGPASSWORD, never argv.
     */
    private static function pgDump(object $connection, string $recordDir): string
    {
        $config = (array) $connection->getConfig();
        // --lock-wait-timeout: the test's own transaction may hold a lock pg_dump waits for
        // (DDL inside RefreshDatabase); without it the dump and the test would wait on each other.
        $command = ['pg_dump', '--schema-only', '--no-owner', '--no-privileges', '--no-comments', '--lock-wait-timeout=5000',
            '--host='.(string) ($config['host'] ?? '127.0.0.1'),
            '--port='.(string) ($config['port'] ?? '5432'),
            '--username='.(string) ($config['username'] ?? 'postgres'),
            (string) ($config['database'] ?? ''),
        ];
        $env = getenv();
        $env['PGPASSWORD'] = (string) ($config['password'] ?? '');
        $process = proc_open($command, [0 => ['file', '/dev/null', 'r'], 1 => ['pipe', 'w'], 2 => ['pipe', 'w']], $pipes, null, $env);
        if (! is_resource($process)) {
            throw new \RuntimeException('cannot start pg_dump');
        }
        $sql = (string) stream_get_contents($pipes[1]);
        $error = (string) stream_get_contents($pipes[2]);
        fclose($pipes[1]);
        fclose($pipes[2]);
        $exit = proc_close($process);
        if ($exit !== 0 || $sql === '') {
            throw new \RuntimeException('pg_dump failed (exit '.$exit.'): '.trim(substr($error, 0, 500)));
        }
        // pg_dump 17+ writes \restrict lines that only psql 17+ understands; they carry no schema.
        $sql = (string) preg_replace('/^\\\\(un)?restrict .*$/m', '', $sql);
        $hash = hash('sha256', $sql);
        $dir = $recordDir.'/ddl';
        if (! is_dir($dir)) {
            @mkdir($dir, 0777, true);
        }
        if (! is_file($dir.'/'.$hash.'.sql')) {
            file_put_contents($dir.'/'.$hash.'.sql', $sql);
        }

        return $hash;
    }

    private static function pgIdent(string $name): string
    {
        return '"'.str_replace('"', '""', $name).'"';
    }

    /**
     * A database value as JSON: binary strings become {"$base64": "..."}.
     */
    private static function value(mixed $value): mixed
    {
        if (is_resource($value)) {
            $value = (string) stream_get_contents($value);
        }
        if (is_string($value) && preg_match('//u', $value) !== 1) {
            return ['$base64' => base64_encode($value)];
        }

        return $value;
    }
}
