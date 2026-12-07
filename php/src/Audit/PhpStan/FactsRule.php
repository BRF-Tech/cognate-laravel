<?php

declare(strict_types=1);

namespace Cognate\Audit\PhpStan;

use PhpParser\Node;
use PHPStan\Analyser\Scope;
use PHPStan\Node\CollectedDataNode;
use PHPStan\Rules\Rule;
use PHPStan\Rules\RuleErrorBuilder;

/**
 * Runs once after the analysis and folds every collector's rows into one error whose
 * metadata carries the facts. FactsErrorFormatter turns that error into the JSON file.
 * This is PHPStan's documented way to extract data (Collector + CollectedDataNode rule
 * + custom error formatter).
 *
 * @implements Rule<CollectedDataNode>
 */
final class FactsRule implements Rule
{
    public const IDENTIFIER = 'cognate.facts';

    public const METADATA_KEY = 'cognate_facts';

    public function __construct(private readonly string $root) {}

    public function getNodeType(): string
    {
        return CollectedDataNode::class;
    }

    public function processNode(Node $node, Scope $scope): array
    {
        $byCollector = [];
        foreach (FactsAggregator::COLLECTORS as $collector) {
            $byCollector[$collector] = $node->get($collector);
        }

        return [
            RuleErrorBuilder::message('Cognate facts (consumed by the cognateFacts error formatter).')
                ->identifier(self::IDENTIFIER)
                ->metadata([self::METADATA_KEY => FactsAggregator::aggregate($this->root, $byCollector)])
                ->nonIgnorable()
                ->build(),
        ];
    }
}
