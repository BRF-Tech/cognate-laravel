<?php

declare(strict_types=1);

namespace Cognate\Audit\PhpStan\Collector;

use PhpParser\Node;
use PhpParser\Node\Expr\NullsafePropertyFetch;
use PhpParser\Node\Expr\PropertyFetch;
use PhpParser\Node\Identifier;
use PHPStan\Analyser\Scope;
use PHPStan\Collectors\Collector;
use PHPStan\Reflection\ReflectionProvider;
use Cognate\Audit\PhpStan\TypeFacts;
use Throwable;

/**
 * Magic Eloquent members as the app uses them: `$post->title`, `$post->author`,
 * `$post->title_upper`. The type is the one Larastan gives the property (from
 * migrations, casts, accessors, relations and `@property` tags), not the narrowed
 * type at the call site. Declared PHP properties are skipped; PropertyCollector has them.
 *
 * @implements Collector<PropertyFetch, list<array<string, mixed>>>
 */
class ModelPropertyFetchCollector implements Collector
{
    public function __construct(private readonly ReflectionProvider $reflectionProvider) {}

    public function getNodeType(): string
    {
        return PropertyFetch::class;
    }

    /**
     * @param PropertyFetch|NullsafePropertyFetch $node
     */
    public function processNode(Node $node, Scope $scope): ?array
    {
        if (! $node->name instanceof Identifier) {
            return null;
        }
        if (! $this->reflectionProvider->hasClass(ModelCollector::MODEL)) {
            return null;
        }

        $model = $this->reflectionProvider->getClass(ModelCollector::MODEL);
        $name = $node->name->toString();
        $rows = [];

        foreach ($scope->getType($node->var)->getObjectClassReflections() as $class) {
            if (! $class->isSubclassOfClass($model) || $class->hasNativeProperty($name)) {
                continue;
            }

            $known = $class->hasProperty($name);
            try {
                $type = $known ? $class->getProperty($name, $scope)->getReadableType() : $scope->getType($node);
            } catch (Throwable) {
                $known = false;
                $type = $scope->getType($node);
            }

            $rows[] = [
                'class' => $class->getName(),
                'name' => $name,
                'type' => TypeFacts::describe($type),
                'mixed' => TypeFacts::isMixed($type),
                'mixed_kind' => TypeFacts::mixedKind($type),
                'known' => $known,
                'file' => $scope->getFile(),
                'line' => $node->getStartLine(),
            ];
        }

        return $rows === [] ? null : $rows;
    }
}
