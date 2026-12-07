<?php

declare(strict_types=1);

namespace Cognate\Audit\PhpStan\Collector;

use PhpParser\Node;
use PHPStan\Analyser\Scope;
use PHPStan\Collectors\Collector;
use PHPStan\Node\InClassMethodNode;
use Cognate\Audit\PhpStan\TypeFacts;

/**
 * One row per method. PHPStan analyses a trait method once per using class; the
 * aggregator keeps one row per declaration and names the trait as its class.
 *
 * @implements Collector<InClassMethodNode, array<string, mixed>>
 */
final class MethodCollector implements Collector
{
    /** Methods whose return type PHPStan implies without a declaration. */
    private const NO_RETURN_FACT = ['__construct', '__destruct'];

    public function getNodeType(): string
    {
        return InClassMethodNode::class;
    }

    public function processNode(Node $node, Scope $scope): ?array
    {
        $method = $node->getMethodReflection();
        if ($method->isPropertyHook()) {
            return null;
        }

        $original = $node->getOriginalNode();
        $class = $node->getClassReflection();
        $trait = $scope->isInTrait() ? $scope->getTraitReflection() : null;
        $contextClass = $class->isAnonymous() ? 'class@anonymous' : $class->getName();
        $signature = TypeFacts::signature($method->getOnlyVariant(), $original);
        $hasReturnFact = ! in_array(strtolower($method->getName()), self::NO_RETURN_FACT, true);

        return [
            'kind' => 'method',
            'class' => $trait !== null ? $trait->getName() : $contextClass,
            'name' => $method->getName(),
            'file' => $scope->getFile(),
            'line' => $node->getStartLine(),
            'in_trait' => $trait !== null,
            'context_class' => $contextClass,
            'visibility' => $original->isPrivate() ? 'private' : ($original->isProtected() ? 'protected' : 'public'),
            'static' => $original->isStatic(),
            'abstract' => $original->isAbstract(),
            'params' => $signature['params'],
            'return' => $hasReturnFact ? $signature['return'] : null,
        ];
    }
}
