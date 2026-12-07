<?php

declare(strict_types=1);

namespace Cognate\Audit\PhpStan\Collector;

use PhpParser\Node;
use PHPStan\Analyser\Scope;
use PHPStan\Collectors\Collector;
use PHPStan\Node\ClassPropertyNode;
use PHPStan\Type\MixedType;
use Cognate\Audit\PhpStan\TypeFacts;
use Throwable;

/**
 * One row per declared property, promoted constructor properties included.
 * Eloquent attributes are not declared properties; ModelPropertyFetchCollector covers them.
 *
 * @implements Collector<ClassPropertyNode, array<string, mixed>>
 */
final class PropertyCollector implements Collector
{
    public function getNodeType(): string
    {
        return ClassPropertyNode::class;
    }

    public function processNode(Node $node, Scope $scope): ?array
    {
        $class = $node->getClassReflection();
        $trait = $scope->isInTrait() ? $scope->getTraitReflection() : null;
        $contextClass = $class->isAnonymous() ? 'class@anonymous' : $class->getName();

        try {
            $reflection = $class->getNativeProperty($node->getName());
            $type = $reflection->getReadableType();
            // Own or inherited PHPDoc (an Eloquent `$fillable` inherits Model's `@var`).
            $phpDoc = $reflection->hasPhpDocType();
        } catch (Throwable) {
            $type = $node->getPhpDocType() ?? $node->getNativeType() ?? new MixedType();
            $phpDoc = $node->getPhpDocType() !== null;
        }

        $nativeType = $node->getNativeType();

        return [
            'kind' => 'property',
            'class' => $trait !== null ? $trait->getName() : $contextClass,
            'name' => $node->getName(),
            'file' => $scope->getFile(),
            'line' => $node->getStartLine(),
            'in_trait' => $trait !== null,
            'context_class' => $contextClass,
            'visibility' => $node->isPrivate() ? 'private' : ($node->isProtected() ? 'protected' : 'public'),
            'static' => $node->isStatic(),
            'readonly' => $node->isReadOnly(),
            'promoted' => $node->isPromoted(),
            'type' => TypeFacts::describe($type),
            'native' => $nativeType !== null,
            'phpdoc' => $phpDoc,
            'mixed' => TypeFacts::isMixed($type),
            'mixed_kind' => TypeFacts::mixedKind($type),
            'native_type' => $nativeType !== null ? TypeFacts::describe($nativeType) : null,
        ];
    }
}
