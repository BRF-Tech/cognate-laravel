<?php

declare(strict_types=1);

namespace Cognate\Bridge\Schema;

use BackedEnum;
use DateTimeInterface;
use Illuminate\Database\Eloquent\Model;
use Cognate\Bridge\Download;
use ReflectionClass;
use ReflectionEnum;
use ReflectionNamedType;
use ReflectionParameter;
use ReflectionProperty;
use ReflectionType;
use Throwable;
use UnitEnum;

/**
 * Turns native types plus PHPDoc into TypeNodes, and refuses what can't cross the bridge.
 *
 * Plain data only: scalars, backed enums, RFC 3339 dates, lists and string-keyed maps of those
 * (the element type comes from PHPDoc), data classes (every constructor parameter a public
 * promoted property), and Eloquent models with a morph alias, which travel as
 * `{"type": alias, "id": key}`. Closures, resources, `mixed`, `object`, `iterable`, untyped
 * parameters, unions other than `T|null`, array shapes and recursive data classes are refused
 * with a SchemaException that names the place.
 */
final class TypeMapper
{
    /** @var array<string, TypeNode> class => shared definition node */
    private array $definitions = [];

    /** @var array<string, string> definition name => class */
    private array $names = [];

    /** @var array<string, true> classes whose definition is being built */
    private array $building = [];

    /** False while a data class's properties are mapped: uploads are method parameters only. */
    private bool $topLevel = true;

    /**
     * @return array<string, TypeNode> definition name => node, in the order they were first used
     */
    public function definitions(): array
    {
        $byName = [];
        foreach ($this->definitions as $node) {
            $byName[(string) $node->defName] = $node;
        }

        return $byName;
    }

    public function parameter(ReflectionParameter $parameter, ?string $docType, ReflectionClass $context, string $where): TypeNode
    {
        if ($parameter->isVariadic()) {
            throw new SchemaException("{$where}: variadic parameters can't cross the bridge.");
        }
        if ($parameter->isPassedByReference()) {
            throw new SchemaException("{$where}: parameters passed by reference can't cross the bridge.");
        }
        $type = $parameter->getType();
        if ($type instanceof ReflectionNamedType && self::isUpload($type->getName())) {
            if (! $this->topLevel) {
                throw new SchemaException("{$where}: an uploaded file is a method parameter of its own, not a property.");
            }
            $node = new TypeNode('upload', false, null, $type->getName());

            return $type->allowsNull() ? $node->nullable() : $node;
        }

        return $this->map($type, $docType, $context, $where);
    }

    public function returnType(?ReflectionType $type, ?string $docType, ReflectionClass $context, string $where): TypeNode
    {
        if ($type instanceof ReflectionNamedType && in_array($type->getName(), ['void', 'null', 'never'], true)) {
            return new TypeNode('null', true);
        }
        if ($type instanceof ReflectionNamedType && $type->getName() === Download::class) {
            if ($type->allowsNull()) {
                throw new SchemaException("{$where}: a Download result can't be null; throw instead.");
            }

            return new TypeNode('download', false, null, Download::class);
        }

        return $this->map($type, $docType, $context, $where);
    }

    public function property(ReflectionProperty $property, ?string $docType, ReflectionClass $context, string $where): TypeNode
    {
        return $this->map($property->getType(), $docType, $context, $where);
    }

    private function map(?ReflectionType $type, ?string $docType, ReflectionClass $context, string $where): TypeNode
    {
        if ($type === null) {
            throw new SchemaException("{$where}: add a native type; untyped values can't cross the bridge.");
        }
        if (! $type instanceof ReflectionNamedType) {
            throw new SchemaException("{$where}: union and intersection types other than `?T` can't cross the bridge ({$type}).");
        }

        $name = $type->getName();
        $nullable = $type->allowsNull() && $name !== 'null' && $name !== 'mixed';

        if ($name === 'array') {
            if ($docType === null) {
                throw new SchemaException("{$where}: `array` needs a PHPDoc type such as `list<int>` or `array<string, string>`.");
            }
            $node = $this->fromDoc(DocTypes::parse($docType), $docType, $context, $where, true);
            if (! in_array($node->kind, ['list', 'map'], true)) {
                throw new SchemaException("{$where}: the PHPDoc type `{$docType}` doesn't describe an array.");
            }

            return $nullable ? $node->nullable() : $node;
        }

        $node = $this->named($name, $context, $where);

        return $nullable ? $node->nullable() : $node;
    }

    /**
     * @param  array<string, mixed>  $doc
     */
    private function fromDoc(array $doc, string $text, ReflectionClass $context, string $where, bool $top = false): TypeNode
    {
        switch ($doc['kind']) {
            case 'unsupported':
                throw new SchemaException("{$where}: the PHPDoc type `{$doc['text']}` can't cross the bridge; use list<T>, array<string, T> or a data class.");
            case 'list':
                return new TypeNode('list', false, $this->fromDoc($doc['item'], $text, $context, $where));
            case 'map':
                $key = $doc['key'];
                if ($key === null || ($key['kind'] === 'name' && in_array(strtolower($key['name']), ['int', 'integer'], true))) {
                    // array<T> and array<int, T>: PHP code builds these as lists.
                    return new TypeNode('list', false, $this->fromDoc($doc['value'], $text, $context, $where));
                }
                if ($key['kind'] !== 'name' || ! in_array(strtolower($key['name']), ['string', 'non-empty-string'], true)) {
                    throw new SchemaException("{$where}: map keys must be `string` or `int` in `{$text}`.");
                }

                return new TypeNode('map', false, $this->fromDoc($doc['value'], $text, $context, $where));
            case 'union':
                $types = $doc['types'];
                $nonNull = array_values(array_filter($types, static fn (array $t) => ! ($t['kind'] === 'name' && strtolower($t['name']) === 'null')));
                if (count($nonNull) !== 1 || count($types) !== 2) {
                    throw new SchemaException("{$where}: union types other than `T|null` can't cross the bridge (`{$text}`).");
                }

                return $this->fromDoc($nonNull[0], $text, $context, $where)->nullable();
            case 'name':
                $name = $doc['name'];
                $lower = strtolower($name);
                if ($lower === 'array') {
                    throw new SchemaException("{$where}: say what the array holds (`list<T>` or `array<string, T>`) in `{$text}`.");
                }
                $builtin = match ($lower) {
                    'int', 'integer', 'positive-int', 'negative-int', 'non-negative-int', 'non-positive-int' => 'int',
                    'float', 'double' => 'float',
                    'string', 'non-empty-string', 'numeric-string', 'lowercase-string' => 'string',
                    'bool', 'boolean' => 'bool',
                    default => null,
                };
                if ($builtin !== null) {
                    return new TypeNode($builtin);
                }

                return $this->named(UseImports::resolve($name, $context), $context, $where);
        }

        throw new SchemaException("{$where}: unsupported PHPDoc type `{$text}`.");
    }

    private function named(string $name, ReflectionClass $context, string $where): TypeNode
    {
        $builtin = match (strtolower($name)) {
            'int' => 'int',
            'float' => 'float',
            'string' => 'string',
            'bool', 'true', 'false' => 'bool',
            default => null,
        };
        if ($builtin !== null) {
            return new TypeNode($builtin);
        }

        $lower = strtolower($name);
        if (in_array($lower, ['mixed', 'object', 'iterable', 'callable', 'resource', 'null', 'void', 'never', 'static', 'self', 'parent'], true)) {
            throw new SchemaException("{$where}: `{$name}` can't cross the bridge; use a concrete plain-data type.");
        }

        if (! class_exists($name) && ! interface_exists($name) && ! enum_exists($name)) {
            throw new SchemaException("{$where}: unknown class `{$name}`.");
        }

        if (is_a($name, \Closure::class, true)) {
            throw new SchemaException("{$where}: closures can't cross the bridge.");
        }
        if ($name === Download::class) {
            throw new SchemaException("{$where}: a Download is only a method's whole result, never a parameter or a property.");
        }
        if (self::isUpload($name)) {
            throw new SchemaException("{$where}: an uploaded file is only a method parameter of its own.");
        }
        if ($name === DateTimeInterface::class || is_a($name, DateTimeInterface::class, true)) {
            return new TypeNode('datetime', false, null, $name);
        }
        if (enum_exists($name)) {
            return $this->enum($name, $where);
        }
        if (is_a($name, Model::class, true)) {
            return $this->model($name, $where);
        }

        return $this->data($name, $where);
    }

    private function enum(string $class, string $where): TypeNode
    {
        if (isset($this->definitions[$class])) {
            return $this->definitions[$class];
        }
        if (! is_a($class, BackedEnum::class, true)) {
            throw new SchemaException("{$where}: only backed enums can cross the bridge (`{$class}` is a pure enum).");
        }
        $reflection = new ReflectionEnum($class);
        $backing = (string) $reflection->getBackingType();
        /** @var list<UnitEnum> $cases */
        $cases = $class::cases();

        return $this->define($class, new TypeNode(
            kind: 'enum',
            class: $class,
            backing: $backing === 'int' ? 'int' : 'string',
            cases: array_map(static fn (BackedEnum $case) => $case->value, $cases),
            defName: $this->name($class, $reflection->getShortName(), $where),
            caseNames: array_map(static fn (UnitEnum $case) => $case->name, $cases),
        ));
    }

    private function model(string $class, string $where): TypeNode
    {
        if (isset($this->definitions[$class])) {
            return $this->definitions[$class];
        }
        $reflection = new ReflectionClass($class);
        if ($reflection->isAbstract()) {
            throw new SchemaException("{$where}: `{$class}` is abstract; name the concrete model.");
        }
        try {
            /** @var Model $model */
            $model = $reflection->newInstance();
        } catch (Throwable $e) {
            throw new SchemaException("{$where}: `{$class}` can't be instantiated to read its morph alias.");
        }
        $alias = $model->getMorphClass();
        if ($alias === $class || $alias === '' || str_contains($alias, '\\')) {
            throw new SchemaException("{$where}: give `{$class}` a morph alias (Relation::enforceMorphMap(['post' => Post::class])); models cross the bridge as {type: alias, id}.");
        }

        return $this->define($class, new TypeNode(
            kind: 'model',
            class: $class,
            alias: $alias,
            keyType: $model->getKeyType() === 'int' ? 'int' : 'string',
            defName: $this->name($class, $reflection->getShortName().'Ref', $where),
        ));
    }

    private function data(string $class, string $where): TypeNode
    {
        if (isset($this->building[$class])) {
            throw new SchemaException("{$where}: `{$class}` refers to itself; recursive data classes aren't supported yet.");
        }
        if (isset($this->definitions[$class])) {
            return $this->definitions[$class];
        }

        $reflection = new ReflectionClass($class);
        if (! $reflection->isInstantiable() || $reflection->isInterface()) {
            throw new SchemaException("{$where}: `{$class}` is not an instantiable class.");
        }
        $constructor = $reflection->getConstructor();
        if ($constructor === null) {
            throw new SchemaException("{$where}: `{$class}` can't cross the bridge: give it a constructor whose parameters are all public promoted properties.");
        }

        $this->building[$class] = true;
        $topLevel = $this->topLevel;
        $this->topLevel = false;
        try {
            $node = new TypeNode(
                kind: 'data',
                class: $class,
                defName: $this->name($class, $reflection->getShortName(), $where),
            );
            $docs = DocTypes::params($constructor->getDocComment());
            foreach ($constructor->getParameters() as $parameter) {
                $propertyWhere = "{$class}::\${$parameter->getName()}";
                if (! $parameter->isPromoted()) {
                    throw new SchemaException("{$where}: `{$class}` can't cross the bridge: constructor parameter \${$parameter->getName()} is not a promoted property.");
                }
                $property = $reflection->getProperty($parameter->getName());
                if (! $property->isPublic()) {
                    throw new SchemaException("{$where}: `{$class}` can't cross the bridge: \${$parameter->getName()} is not public.");
                }
                $doc = $docs[$parameter->getName()] ?? DocTypes::varType($property->getDocComment());
                $node->properties[$parameter->getName()] = $this->parameter($parameter, $doc, $reflection, $propertyWhere);
                if ($parameter->isDefaultValueAvailable()) {
                    $node->optional[] = $parameter->getName();
                }
            }
        } finally {
            unset($this->building[$class]);
            $this->topLevel = $topLevel;
        }

        return $this->define($class, $node);
    }

    /**
     * Whether a class is an uploaded file a method takes as an argument: Laravel's UploadedFile
     * or Symfony's.
     */
    public static function isUpload(string $class): bool
    {
        return $class === \Illuminate\Http\UploadedFile::class
            || $class === \Symfony\Component\HttpFoundation\File\UploadedFile::class;
    }

    private function define(string $class, TypeNode $node): TypeNode
    {
        return $this->definitions[$class] = $node;
    }

    private function name(string $class, string $name, string $where): string
    {
        if (isset($this->names[$name]) && $this->names[$name] !== $class) {
            throw new SchemaException("{$where}: two classes are named `{$name}` ({$this->names[$name]} and {$class}); rename one, the schema names definitions by their short class name.");
        }
        $this->names[$name] = $class;

        return $name;
    }
}
