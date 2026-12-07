<?php

declare(strict_types=1);

namespace Cognate\Audit\PhpStan;

use PhpParser\Node;
use PhpParser\Node\Expr\Variable;
use PhpParser\Node\FunctionLike;
use PHPStan\Reflection\ExtendedParametersAcceptor;
use PHPStan\Type\Generic\TemplateType;
use PHPStan\Type\MixedType;
use PHPStan\Type\Type;
use PHPStan\Type\VerbosityLevel;

/**
 * Turns PHPStan types into the plain values of the `cognate.php-facts/1` document.
 *
 * "mixed" means explicit `mixed` (declared natively or in PHPDoc) or implicit mixed
 * (nothing declared). A template type such as `T` is not mixed: it maps to a Rust generic.
 */
final class TypeFacts
{
    public static function describe(Type $type): string
    {
        return $type->describe(VerbosityLevel::precise());
    }

    public static function isMixed(Type $type): bool
    {
        return $type instanceof MixedType && ! $type instanceof TemplateType;
    }

    public static function mixedKind(Type $type): ?string
    {
        if (! $type instanceof MixedType || $type instanceof TemplateType) {
            return null;
        }

        return $type->isExplicitMixed() ? 'explicit' : 'implicit';
    }

    /**
     * False for the implicit mixed PHPStan uses when nothing is declared.
     */
    public static function isDeclared(Type $type): bool
    {
        return ! ($type instanceof MixedType && ! $type instanceof TemplateType && ! $type->isExplicitMixed());
    }

    /**
     * @return array{params: list<array<string, mixed>>, return: array<string, mixed>}
     */
    public static function signature(ExtendedParametersAcceptor $variant, FunctionLike $node): array
    {
        $paramNodes = [];
        foreach ($node->getParams() as $paramNode) {
            if ($paramNode->var instanceof Variable && is_string($paramNode->var->name)) {
                $paramNodes[$paramNode->var->name] = $paramNode;
            }
        }

        $params = [];
        foreach ($variant->getParameters() as $param) {
            $type = $param->getType();
            $paramNode = $paramNodes[$param->getName()] ?? null;
            $native = $paramNode instanceof Node\Param && $paramNode->type !== null;
            $params[] = [
                'name' => $param->getName(),
                'type' => self::describe($type),
                'native' => $native,
                'phpdoc' => self::isDeclared($param->getPhpDocType()),
                'mixed' => self::isMixed($type),
                'mixed_kind' => self::mixedKind($type),
                'native_type' => $native ? self::describe($param->getNativeType()) : null,
                'optional' => $param->isOptional(),
                'variadic' => $param->isVariadic(),
                'by_ref' => $param->passedByReference()->yes(),
            ];
        }

        $returnType = $variant->getReturnType();
        $returnNative = $node->getReturnType() !== null;

        return [
            'params' => $params,
            'return' => [
                'type' => self::describe($returnType),
                'native' => $returnNative,
                'phpdoc' => self::isDeclared($variant->getPhpDocReturnType()),
                'mixed' => self::isMixed($returnType),
                'mixed_kind' => self::mixedKind($returnType),
                'native_type' => $returnNative ? self::describe($variant->getNativeReturnType()) : null,
            ],
        ];
    }
}
