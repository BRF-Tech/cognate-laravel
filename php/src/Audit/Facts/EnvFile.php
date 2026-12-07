<?php

declare(strict_types=1);

namespace Cognate\Audit\Facts;

/**
 * Builds the throwaway `.env` of the work copy from the app's `.env.example`.
 *
 * Only `.env.example` is read; the app's real `.env` files are never copied or opened.
 * Values of keys that look secret are dropped even from `.env.example`, then the
 * overrides below point every store at something local and harmless: SQLite for the
 * database, `array` for cache and session, `sync` for queues, `array` for mail.
 */
final class EnvFile
{
    /** Key names whose example values are not carried over. */
    public const SECRET_PATTERN = '/(KEY|SECRET|TOKEN|PASSWORD|PASSWD|PASS|PWD|DSN|PRIVATE|CREDENTIAL|AUTH|SALT|SIGNATURE|WEBHOOK|COOKIE|CERT)/i';

    /**
     * @return array<string, string> the overrides, in the order they are written
     */
    public static function overrides(string $databaseFile): array
    {
        return [
            'APP_ENV' => 'local',
            'APP_KEY' => 'base64:'.base64_encode(random_bytes(32)),
            'APP_DEBUG' => 'false',
            'APP_URL' => 'http://localhost',
            'APP_MAINTENANCE_DRIVER' => 'file',
            'DB_CONNECTION' => 'sqlite',
            'DB_DATABASE' => $databaseFile,
            'DB_URL' => '',
            'DB_FOREIGN_KEYS' => 'true',
            'CACHE_STORE' => 'array',
            'CACHE_DRIVER' => 'array',
            'SESSION_DRIVER' => 'array',
            'QUEUE_CONNECTION' => 'sync',
            'BROADCAST_CONNECTION' => 'log',
            'BROADCAST_DRIVER' => 'log',
            'MAIL_MAILER' => 'array',
            'FILESYSTEM_DISK' => 'local',
            'LOG_CHANNEL' => 'single',
            'LOG_STACK' => 'single',
            'TELESCOPE_ENABLED' => 'false',
            'PULSE_ENABLED' => 'false',
            'NIGHTWATCH_ENABLED' => 'false',
            'DEBUGBAR_ENABLED' => 'false',
            'SENTRY_LARAVEL_DSN' => '',
            'SENTRY_DSN' => '',
        ];
    }

    /**
     * @param array<string, string> $extra more overrides, applied after the defaults above
     * @return array{contents: string, keys: list<string>, blanked: int}
     */
    public static function build(?string $example, string $databaseFile, array $extra = []): array
    {
        $overrides = array_merge(self::overrides($databaseFile), $extra);
        $lines = ['# Written by Cognate for an isolated copy of the app. Not the app\'s real .env.'];
        $keys = [];
        $blanked = 0;

        foreach (self::parse($example ?? '') as $key => $value) {
            if (array_key_exists($key, $overrides)) {
                continue;
            }
            if (preg_match(self::SECRET_PATTERN, $key) === 1 && $value !== '') {
                $value = '';
                $blanked++;
            }
            $lines[] = $key.'='.self::quote($value);
            $keys[] = $key;
        }

        $lines[] = '';
        $lines[] = '# Cognate overrides';
        foreach ($overrides as $key => $value) {
            $lines[] = $key.'='.self::quote($value);
            $keys[] = $key;
        }

        return ['contents' => implode("\n", $lines)."\n", 'keys' => $keys, 'blanked' => $blanked];
    }

    /**
     * Keys and raw values of a dotenv file (comments and blank lines skipped).
     *
     * @return array<string, string>
     */
    public static function parse(string $contents): array
    {
        $values = [];
        foreach (preg_split('/\R/', $contents) ?: [] as $line) {
            $line = trim($line);
            if ($line === '' || str_starts_with($line, '#')) {
                continue;
            }
            if (str_starts_with($line, 'export ')) {
                $line = trim(substr($line, 7));
            }
            if (preg_match('/^([A-Za-z_][A-Za-z0-9_.]*)\s*=\s*(.*)$/', $line, $m) !== 1) {
                continue;
            }
            $value = $m[2];
            if (preg_match('/^"((?:[^"\\\\]|\\\\.)*)"/', $value, $q) === 1) {
                $value = stripcslashes($q[1]);
            } elseif (preg_match("/^'([^']*)'/", $value, $q) === 1) {
                $value = $q[1];
            } else {
                $value = trim(preg_replace('/\s+#.*$/', '', $value) ?? '');
            }
            $values[$m[1]] = $value;
        }

        return $values;
    }

    private static function quote(string $value): string
    {
        if ($value === '' || preg_match('/^[A-Za-z0-9_.:\/@,+=-]+$/', $value) === 1) {
            return $value;
        }

        return '"'.addcslashes($value, "\"\\\n\r").'"';
    }
}
