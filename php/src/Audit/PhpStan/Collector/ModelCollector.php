<?php

declare(strict_types=1);

namespace Cognate\Audit\PhpStan\Collector;

use PhpParser\Node;
use PHPStan\Analyser\Scope;
use PHPStan\Collectors\Collector;
use PHPStan\Node\InClassNode;
use PHPStan\Reflection\ReflectionProvider;

/**
 * One row per class that extends Eloquent's Model. The list drives `model:show`.
 *
 * @implements Collector<InClassNode, array<string, mixed>>
 */
final class ModelCollector implements Collector
{
    public const MODEL = 'Illuminate\\Database\\Eloquent\\Model';

    public function __construct(private readonly ReflectionProvider $reflectionProvider) {}

    public function getNodeType(): string
    {
        return InClassNode::class;
    }

    public function processNode(Node $node, Scope $scope): ?array
    {
        $class = $node->getClassReflection();
        if ($class->isAnonymous() || $class->isInterface() || $class->isTrait() || $class->isEnum()) {
            return null;
        }
        if (! $this->reflectionProvider->hasClass(self::MODEL)) {
            return null;
        }
        if (! $class->isSubclassOfClass($this->reflectionProvider->getClass(self::MODEL))) {
            return null;
        }

        return [
            'class' => $class->getName(),
            'file' => $scope->getFile(),
            'line' => $node->getStartLine(),
            'abstract' => $class->isAbstract(),
        ];
    }
}
