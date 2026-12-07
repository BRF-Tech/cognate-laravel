<?php

declare(strict_types=1);

namespace Cognate\Bridge\Console;

use Illuminate\Console\Command;
use Cognate\Bridge\Schema\SchemaException;
use Cognate\Bridge\ServiceRegistry;

/**
 * `php artisan cognate:schema [--output=schema.json]`: writes the bridge schema without a running
 * server, for `cargo cognate bridge generate --schema schema.json`. Fails (exit 1) when an exposed
 * signature can't cross the bridge, so CI catches it before deploy.
 */
final class SchemaCommand extends Command
{
    protected $signature = 'cognate:schema {--output= : Write the schema to this file instead of stdout}';

    protected $description = 'Write the Cognate bridge schema (JSON Schema of the #[Expose] methods)';

    public function handle(ServiceRegistry $registry): int
    {
        try {
            $schema = $registry->schema();
        } catch (SchemaException $e) {
            $this->error($e->getMessage());

            return self::FAILURE;
        }

        $json = json_encode($schema, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR)."\n";
        $output = $this->option('output');
        if (is_string($output) && $output !== '') {
            file_put_contents($output, $json);
            $this->info("Wrote {$output} ({$schema['digest']})");

            return self::SUCCESS;
        }

        $this->output->write($json, false, \Symfony\Component\Console\Output\OutputInterface::OUTPUT_RAW);

        return self::SUCCESS;
    }
}
