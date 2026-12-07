<?php

declare(strict_types=1);

namespace Cognate\Bridge;

use Cognate\Bridge\Schema\DocTypes;
use Cognate\Bridge\Schema\MethodDefinition;
use Cognate\Bridge\Schema\SchemaException;
use Cognate\Bridge\Schema\SchemaWriter;
use Cognate\Bridge\Schema\TypeMapper;
use ReflectionClass;
use ReflectionMethod;

/**
 * The allow list: every method the bridge may call, read from the classes listed in
 * `cognate-bridge.services` that carry #[Expose], and from their methods that carry #[Expose].
 *
 * The call endpoint looks a method up here by service and method name and invokes only what it
 * finds; a name from the request is never turned into a class or method name. Built once per
 * process (FrankenPHP and Octane workers keep it between requests).
 */
final class ServiceRegistry
{
    /** @var array<string, array<string, MethodDefinition>>|null */
    private ?array $services = null;

    /** @var array<string, mixed>|null */
    private ?array $schema = null;

    /**
     * @param  list<class-string>  $classes
     */
    public function __construct(private readonly array $classes)
    {
    }

    public function method(string $service, string $method): ?MethodDefinition
    {
        return $this->services()[$service][$method] ?? null;
    }

    /**
     * @return array<string, mixed>
     */
    public function schema(): array
    {
        if ($this->schema === null) {
            $this->services();
        }

        return $this->schema ?? [];
    }

    public function digest(): string
    {
        return (string) $this->schema()['digest'];
    }

    /**
     * @return array<string, array<string, MethodDefinition>>
     */
    public function services(): array
    {
        if ($this->services !== null) {
            return $this->services;
        }

        $mapper = new TypeMapper;
        $services = [];
        $owners = [];
        foreach ($this->classes as $class) {
            if (! is_string($class) || ! class_exists($class)) {
                throw new SchemaException('cognate-bridge.services lists `'.(is_string($class) ? $class : get_debug_type($class)).'`, which is not a class.');
            }
            $reflection = new ReflectionClass($class);
            $attribute = $reflection->getAttributes(Expose::class)[0] ?? null;
            if ($attribute === null) {
                throw new SchemaException("`{$class}` is listed in cognate-bridge.services but has no #[Cognate\\Bridge\\Expose] attribute.");
            }
            if (! $reflection->isInstantiable()) {
                throw new SchemaException("`{$class}` is listed in cognate-bridge.services but can't be instantiated.");
            }
            /** @var Expose $expose */
            $expose = $attribute->newInstance();
            $service = $expose->name ?? self::serviceName($reflection->getShortName());
            if (! preg_match('/^[a-z][a-z0-9_]{0,63}$/', $service)) {
                throw new SchemaException("`{$class}`: the service name `{$service}` must be lowercase letters, digits and underscores, starting with a letter.");
            }
            if (isset($owners[$service])) {
                throw new SchemaException("Two classes expose the service `{$service}`: {$owners[$service]} and {$class}.");
            }
            $owners[$service] = $class;
            $services[$service] = $this->methods($reflection, $service, $mapper);
        }

        $this->schema = SchemaWriter::document($services, $mapper->definitions());

        return $this->services = $services;
    }

    /**
     * @return array<string, MethodDefinition>
     */
    private function methods(ReflectionClass $class, string $service, TypeMapper $mapper): array
    {
        $methods = [];
        foreach ($class->getMethods() as $method) {
            $attribute = $method->getAttributes(Expose::class)[0] ?? null;
            if ($attribute === null) {
                continue;
            }
            $where = "{$service}.{$method->getName()}() ({$class->getName()}::{$method->getName()})";
            if (! $method->isPublic() || $method->isStatic() || $method->isAbstract() || $method->isConstructor()) {
                throw new SchemaException("{$where}: only public, non-static methods can be exposed.");
            }
            /** @var Expose $expose */
            $expose = $attribute->newInstance();
            $name = $expose->name ?? $method->getName();
            if (! preg_match('/^[A-Za-z][A-Za-z0-9_]{0,63}$/', $name)) {
                throw new SchemaException("{$where}: the method name `{$name}` must be letters, digits and underscores, starting with a letter.");
            }
            if (isset($methods[$name])) {
                throw new SchemaException("{$where}: `{$service}.{$name}` is exposed twice.");
            }
            $methods[$name] = $this->definition($class, $method, $service, $name, $expose, $mapper, $where);
        }

        return $methods;
    }

    private function definition(ReflectionClass $class, ReflectionMethod $method, string $service, string $name, Expose $expose, TypeMapper $mapper, string $where): MethodDefinition
    {
        $context = $method->getDeclaringClass();
        $doc = $method->getDocComment();
        $paramDocs = DocTypes::params($doc);
        $parameters = [];
        $optional = [];
        foreach ($method->getParameters() as $parameter) {
            $parameterName = $parameter->getName();
            $parameters[$parameterName] = $mapper->parameter(
                $parameter,
                $paramDocs[$parameterName] ?? null,
                $context,
                "{$where}: parameter \${$parameterName}",
            );
            if ($parameter->isDefaultValueAvailable()) {
                $optional[] = $parameterName;
            }
        }
        $returns = $mapper->returnType($method->getReturnType(), DocTypes::returnType($doc), $context, "{$where}: return type");
        if ($expose->actingAs !== null && ! in_array($expose->actingAs, [Expose::ACTING_AS_REQUIRED, Expose::ACTING_AS_OPTIONAL], true)) {
            throw new SchemaException("{$where}: actingAs must be 'required' or 'optional'.");
        }

        return new MethodDefinition(
            service: $service,
            name: $name,
            class: $class->getName(),
            phpMethod: $method->getName(),
            parameters: $parameters,
            optional: $optional,
            returns: $returns,
            idempotent: $expose->idempotent,
            description: DocTypes::summary($doc),
            requiresUser: $expose->actingAs === Expose::ACTING_AS_REQUIRED,
        );
    }

    private static function serviceName(string $shortName): string
    {
        $base = preg_replace('/Service$/', '', $shortName) ?: $shortName;

        return strtolower((string) preg_replace('/(?<!^)[A-Z]/', '_$0', $base));
    }
}
