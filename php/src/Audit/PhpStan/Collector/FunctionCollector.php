<?php

declare(strict_types=1);

namespace Cognate\Audit\PhpStan\Collector;

use PhpParser\Node;
use PHPStan\Analyser\Scope;
use PHPStan\Collectors\Collector;
use PHPStan\Node\InFunctionNode;
use Cognate\Audit\PhpStan\TypeFacts;

/**
 * One row per free function: parameters and return type as PHPStan resolves them.
 *
 * @implements Collector<InFunctionNode, array<string, mixed>>
 */
final class FunctionCollector implements Collector
{
    public function getNodeType(): string
    {
        return InFunctionNode::class;
    }

    public function processNode(Node $node, Scope $scope): ?array
    {
        $reflection = $node->getFunctionReflection();
        $signature = TypeFacts::signature($reflection->getOnlyVariant(), $node->getOriginalNode());

        return [
            'kind' => 'function',
            'class' => null,
            'name' => $reflection->getName(),
            'file' => $scope->getFile(),
            'line' => $node->getStartLine(),
            'params' => $signature['params'],
            'return' => $signature['return'],
        ];
    }
}
