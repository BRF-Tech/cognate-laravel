<?php

declare(strict_types=1);

namespace Cognate\Audit\PhpStan;

use PHPStan\Command\AnalysisResult;
use PHPStan\Command\ErrorFormatter\ErrorFormatter;
use PHPStan\Command\Output;
use RuntimeException;

/**
 * `--error-format=cognateFacts`: writes the facts to the configured file and nothing else.
 *
 * The app's own PHPStan errors don't end up in the facts; only their count does
 * (`analysis.app_errors`). The exit code is 0 whenever the file is written, so app
 * errors never stop the audit.
 */
final class FactsErrorFormatter implements ErrorFormatter
{
    public const SCHEMA = 'cognate.php-facts.phpstan/1';

    public function __construct(
        private readonly string $root,
        private readonly string $output,
    ) {}

    public function formatErrors(AnalysisResult $analysisResult, Output $output): int
    {
        $facts = null;
        $appErrors = 0;
        $appErrorsByIdentifier = [];
        foreach ($analysisResult->getFileSpecificErrors() as $error) {
            if ($error->getIdentifier() === FactsRule::IDENTIFIER) {
                $facts = $error->getMetadata()[FactsRule::METADATA_KEY] ?? null;

                continue;
            }
            $appErrors++;
            $identifier = $error->getIdentifier() ?? 'unidentified';
            $appErrorsByIdentifier[$identifier] = ($appErrorsByIdentifier[$identifier] ?? 0) + 1;
        }
        // Errors that belong to no file: the app didn't boot, an autoload or bootstrap file
        // failed. They usually explain an empty or partial result, so they are kept.
        $generalErrors = array_values(array_map('strval', $analysisResult->getNotFileSpecificErrors()));
        $appErrors += count($generalErrors);
        ksort($appErrorsByIdentifier, SORT_STRING);

        $internalErrors = [];
        foreach ($analysisResult->getInternalErrorObjects() as $internalError) {
            $internalErrors[] = $internalError->getMessage().' ('.$internalError->getContextDescription().')';
        }

        $factsFrom = 'rule';
        if (! is_array($facts)) {
            // PHPStan skips CollectedDataNode rules after an internal error. The collected
            // rows of every other file are still here, so build the facts from them instead
            // of losing the whole app to one file.
            $byCollector = [];
            foreach ($analysisResult->getCollectedData() as $collected) {
                $byCollector[$collected->getCollectorType()][$collected->getFilePath()][] = $collected->getData();
            }
            $facts = FactsAggregator::aggregate($this->root, $byCollector);
            $factsFrom = 'collected-data';
        }

        $document = [
            'schema' => self::SCHEMA,
            'types' => $facts['types'],
            'models' => $facts['models'],
            'analysis' => [
                'facts_from' => $factsFrom,
                'app_errors' => $appErrors,
                'app_errors_by_identifier' => $appErrorsByIdentifier === [] ? new \stdClass() : $appErrorsByIdentifier,
                'internal_errors' => $internalErrors,
                'general_errors' => array_slice($generalErrors, 0, 20),
                'warnings' => array_values($analysisResult->getWarnings()),
            ],
        ];

        $json = json_encode($document, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_INVALID_UTF8_SUBSTITUTE | JSON_THROW_ON_ERROR);
        if (file_put_contents($this->output, $json."\n") === false) {
            throw new RuntimeException('Cannot write the facts to '.$this->output);
        }

        $output->writeLineFormatted(sprintf(
            'cognate facts: %d symbols, %d models, %d app errors (not part of the facts), %d internal errors -> %s',
            count($facts['types']['symbols']),
            count($facts['models']),
            $appErrors,
            count($internalErrors),
            $this->output,
        ));

        return 0;
    }
}
